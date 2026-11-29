<p align="center">
  <img src="docs/readme/faces/research-scout.png" width="64" alt="Research Scout">
  <img src="docs/readme/faces/chief-of-staff.png" width="72" alt="Chief of Staff">
  <img src="docs/readme/faces/writing-desk.png" width="80" alt="Writing Desk">
  <img src="docs/readme/faces/cookie.png" width="120" alt="Cookie">
  <img src="docs/readme/faces/inbox-triage.png" width="80" alt="Inbox Triage">
  <img src="docs/readme/faces/gym-trainer.png" width="72" alt="Gym Trainer">
  <img src="docs/readme/faces/daily-brief.png" width="64" alt="Daily Brief">
</p>

<h1 align="center">Cookie</h1>
<p align="center"><b>by <a href="https://enkeon.com">Enkeon</a></b></p>

<h3 align="center">Your own team of AI agents. Each with its own computer.</h3>

<p align="center">We're building the most powerful multi-agent system in the world, and it's open source.</p>

<p align="center">
  <img src="docs/readme/cookie-chat.png" width="860" alt="Cookie on the Mac: your team on the left, a chat with one of your agents">
</p>

---

## What is Cookie?

Cookie is an app where you build a team of AI agents and work with them like
teammates.

You hire an agent for a job, in your own words: *"chase my unpaid invoices"*,
*"plan my week every Monday"*, *"research competitors and write me a report"*.
Each agent gets a name, a face, its own memory and its own computer. Then it
gets to work.

It doesn't stop at answering. It does the job: it researches, writes, builds,
books, buys, publishes, and comes back with the finished thing.

## What your agents can do

- **Anything a person can do at a computer.** Browse the web, fill in forms,
  use apps, write code, crunch data, make slides, documents, sheets, pictures
  and video.
- **Get their own tools.** If a job needs software an agent doesn't have, it
  installs it and carries on.
- **Work for hours or days.** Start a big job, close your laptop, and get
  told when it's done.
- **Work side by side.** One agent splits a big job into parts, runs them at
  the same time, and keeps the best result.
- **Build and publish.** Ask for a website or a dashboard and get a real link
  you can open and share.
- **Book and buy.** An agent finds it, compares it and fills everything in.
  You see exactly what and how much, and say yes.
- **Show their work.** Everything an agent makes opens right in the chat:
  flip through slides, edit a deck, compare versions, watch its browser live
  and take the wheel whenever you like.
- **Meet you where you are.** Talk to your team in the app, by voice, or from
  Slack, Discord, Microsoft Teams, Telegram, WhatsApp, Signal, iMessage and
  mail.
- **Get better every week.** Agents learn your style, pick up new skills, and
  show you each improvement.

## Parallax: a computer for every agent

Most AI lives in a chat box. Cookie's agents live on **Parallax**, a computer
built for agents.

- **Worlds.** An agent can copy its whole workspace in an instant, try five
  ideas at once, and rewind anything. Mistakes cost nothing.
- **Vaults.** A full Linux machine of the agent's own, sized to the job. It
  keeps its files and software between jobs, and sleeps when it's idle.
- **You stay in charge.** Agents try things freely inside their own computer.
  Anything that sends, pays, deletes or goes public waits for your yes.

## What is Enkeon?

[Enkeon](https://enkeon.com) is the memory your agents and your AI tools
share.

Tell Claude about a decision on Monday, and Cursor knows it on Thursday.
Enkeon keeps your decisions, plans and facts, with the reasons behind them,
and every tool you connect reads from the same memory.

Cookie's agents grow inside Enkeon:

- **Spaces.** Each project, client or team gets its own space with its own
  memory. An agent working in a space learns that space and keeps getting
  better at it.
- **Teams that talk.** Your agents talk to each other, and to other people's
  agents. Invite a teammate's agent, and the two teams work together.
- **Your apps and data.** Connect Gmail, Calendar, Notion, Slack and more, or
  databases like Postgres, MySQL, Snowflake and BigQuery. Your agents work
  with your real information.
- **Hosted computers.** Sign in with Enkeon and every agent gets a Parallax
  computer in the cloud, ready in seconds.

## Why Cookie is different

ChatGPT agents, Grok bots and Hermes give you an assistant. Cookie gives you
a team that is yours.

| | Cookie |
|---|---|
| **Who you work with** | A team you build yourself, each agent with its own job, memory and personality |
| **Where the work happens** | On each agent's own computer, with any software the job needs |
| **How long a job can run** | Minutes, hours or days, with a message when it's done |
| **What it remembers** | Everything worth keeping, shared with all your AI tools through Enkeon |
| **How it improves** | It learns on the job, and you see every change |
| **Which AI model** | Any: Claude, GPT, Gemini, or models running on your own machine |
| **Who is in control** | You. Nothing is sent, paid or published without your yes |
| **Who owns it** | You. It's open source and runs on your own computer |

## Get started

You need a Mac, [Rust](https://rustup.rs) and the Tauri CLI
(`cargo install tauri-cli --locked`).

```sh
git clone https://github.com/DevbyNaveen/cookie-agents
cd cookie-agents/desktop
./run.sh
```

Then:

1. **Add a model.** Open Settings → Models and paste a key (Anthropic, OpenAI
   or Gemini), or use a model on your Mac with Ollama.
2. **Hire your first agent.** Pick a starter from the crew or describe the
   job yourself.
3. **Give it work.** Type or talk. Approve what it asks, and open what it
   makes.
4. **Sign in with Enkeon** (optional) for shared memory, your apps, and a
   cloud computer for every agent.

Want the team to keep working while your laptop sleeps? Run it on a server:
see [`desktop/RUNNER.md`](desktop/RUNNER.md).

## Learn more

- [`docs/REFERENCE.md`](docs/REFERENCE.md): the full technical reference, the
  `cookie` command and what's in each folder.
- [`parallax/`](parallax/): the computer built for agents.
- [enkeon.com](https://enkeon.com): memory for all your AI tools.

## License

Open source. See [`LICENSE`](LICENSE).
