#!/bin/bash
# Turn a copy of the Parallax host (an image of a machine set up by setup.sh and update.sh)
# into Enkeon's hosted host: always on, nobody's old data, the current Parallax, the gateway's
# secret from Parameter Store (/parallax/hosted/gateway-secret). Run it as root through SSM.
#
# The machine (as set up 2026-11-29): r8i.large Spot (persistent, stops on interruption),
# nested virtualization on, 100 GB gp3 encrypted, IMDSv2 only, role parallax-hosted-host,
# security group parallax-hosted (4610 from CloudFront's origin-facing prefix list only),
# an Elastic IP, and CloudFront in front (no caching, all headers, 60 s origin timeout).
# Never tag it project=cookie-parallax: that tag lets a person's own Cookie server start,
# stop and run commands on a machine.
set -euo pipefail
say(){ echo "PXH $*"; logger -t parallax-hosted "$*"; }
export HOME=/root DEBIAN_FRONTEND=noninteractive
# Always on: no idle poweroff.
systemctl disable --now cookie-idle.timer >/dev/null 2>&1 || true
rm -f /etc/systemd/system/cookie-idle.timer /etc/systemd/system/cookie-idle.service /etc/systemd/system/timers.target.wants/cookie-idle.timer
systemctl stop parallax
# Nobody's old worlds, vaults, ledger, tokens or meters: only the vault image and kernel stay.
cd /var/lib/parallax && find . -mindepth 1 -maxdepth 1 ! -name images -exec rm -rf {} +
rm -rf /var/lib/cookie && mkdir -p /var/lib/cookie
say "kept: $(ls /var/lib/parallax) ($(du -sh /var/lib/parallax/images | cut -f1))"
# A disk restored from a snapshot loads lazily: read the vault image once, or the first vault
# boots slower than the CDN waits.
T0=$(date +%s); cat /var/lib/parallax/images/rootfs.ext4 > /dev/null; say "image warmed in $(( $(date +%s)-T0 ))s"
# The current Parallax.
. /root/.cargo/env
/snap/bin/aws s3 cp s3://cookie-parallax-558262519931-eun1/src/parallax-hosted.tgz /root/parallax-hosted.tgz --only-show-errors
rm -rf /root/parallax && tar xzf /root/parallax-hosted.tgz -C /root 2>/dev/null
cd /root/parallax && T0=$(date +%s) && cargo build --release -q > /root/build-px.log 2>&1 && say "parallax built in $(( $(date +%s)-T0 ))s"
install -m755 target/release/parallax /usr/local/bin/parallax
cat > /usr/local/bin/parallax-hosted-start <<'S'
#!/bin/bash
# The gateway's secret comes from Parameter Store at each start and lives only in this process.
set -euo pipefail
export PARALLAX_GATEWAY_SECRET="$(/snap/bin/aws ssm get-parameter --name /parallax/hosted/gateway-secret --with-decryption --query Parameter.Value --output text --region eu-north-1)"
# Answer within the CDN's minute while a first boot copies its disk.
# Other people's machines: only inside the jailer, and apps at their own addresses when there is a domain.
export PARALLAX_REQUIRE_JAILER=1
[ -f /etc/parallax-domain ] && export PARALLAX_DOMAIN="$(cat /etc/parallax-domain)"
export PARALLAX_OPEN_WAIT_SECS=40 PARALLAX_HOME=/var/lib/parallax PARALLAX_BIND=0.0.0.0 HOME=/root
exec /usr/local/bin/parallax serve --port 4610
S
chmod 755 /usr/local/bin/parallax-hosted-start
mkdir -p /etc/systemd/system/parallax.service.d
cat > /etc/systemd/system/parallax.service.d/hosted.conf <<'C'
[Unit]
Description=Parallax: Enkeon's hosted computers (reached through CloudFront, signed by the gateway)
After=cookie-vaultnet.service
[Service]
Environment=
ExecStart=
ExecStart=/usr/local/bin/parallax-hosted-start
Restart=always
RestartSec=3
C
systemctl daemon-reload && systemctl enable cookie-vaultnet.service parallax.service >/dev/null 2>&1
systemctl restart cookie-vaultnet parallax
for i in $(seq 1 20); do curl -s -o /dev/null http://127.0.0.1:4610/usage && break; sleep 1; done
say "parallax $(systemctl is-active parallax) | unsigned /mcp: $(curl -s -o /dev/null -w %{http_code} -X POST -H 'content-type: application/json' -d '{}' http://127.0.0.1:4610/mcp) | vault chain: $(iptables -S COOKIE-VAULT 2>/dev/null | wc -l) rules | kvm: $(test -c /dev/kvm && echo yes || echo NO) | disk: $(df -h / | tail -1 | awk '{print $2" "$4" free"}')"
