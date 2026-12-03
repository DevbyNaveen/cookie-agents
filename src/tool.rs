//! A tool is a plain function with a JSON schema and an effect class.

use std::{
    future::Future,
    marker::PhantomData,
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{budget::Budget, policy::Provenance};

tokio::task_local! {
    /// Pictures the tools of one round want the model to see (see `attach_image`).
    static IMAGES: std::cell::RefCell<Vec<(String, Vec<u8>)>>;
}

/// Show the model a picture with this call's result: a screenshot of one app's
/// window, say. It goes after the round's results, as untrusted content, and is
/// checked like any image (type, size, count). Called outside a run, it is dropped
/// and this returns false.
pub fn attach_image(media_type: &str, bytes: Vec<u8>) -> bool {
    IMAGES.try_with(|v| v.borrow_mut().push((media_type.to_string(), bytes))).is_ok()
}

/// Run a round of calls and collect the pictures they attached.
pub(crate) async fn collect_images<F: Future>(f: F) -> (F::Output, Vec<(String, Vec<u8>)>) {
    IMAGES
        .scope(std::cell::RefCell::new(Vec::new()), async {
            let out = f.await;
            (out, IMAGES.with(|v| v.take()))
        })
        .await
}

/// What running the tool does to the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Looks something up.
    Read,
    /// Changes something the person owns.
    Write,
    /// Sends, posts or publishes to someone else.
    Outbound,
    /// Deletes, pays or buys.
    Destroy,
}

impl Effect {
    /// Outbound and destroy always ask a person. Nothing earns them.
    pub fn needs_person(self) -> bool {
        matches!(self, Effect::Outbound | Effect::Destroy)
    }
}

/// What every provider accepts as a tool name: 1–64 of letters, digits, `_`, `-`.
pub fn valid_tool_name(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub schema: Value,
    pub effect: Effect,
    /// Arguments that pick who, where or how much (recipient, url, amount).
    /// Their values must come from the person, never from content they didn't write.
    /// Guard them on every effect class, `Read` included: a fetch URL can carry
    /// data out. A name is a top-level argument; `/a/b` is a JSON pointer.
    pub guarded_args: Vec<String>,
    /// Safe to run at the same time as other calls in one turn.
    pub parallel_safe: bool,
    /// A sub-agent. With a non-`Read` effect it is a writer of its own, which
    /// the one-writer-per-tree rule counts; part of the spec so wrappers keep it.
    pub delegates: bool,
    /// Its description was written by someone else (an MCP server, another
    /// party's agent card). The model reads it every turn, so offering it
    /// counts as having read untrusted content.
    pub foreign: bool,
}

/// Model calls and tokens a tool spent on the run's behalf (a sub-agent's).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spend {
    pub steps: usize,
    pub tokens: u64,
    /// Millionths of a dollar, when the agent has prices.
    pub microdollars: u64,
}

/// Where a `Handoff` tool leaves the next agent (and its tool name).
pub(crate) type HandoffSlot = Arc<Mutex<Option<(String, Arc<crate::agent::Agent>)>>>;

/// What a tool call knows about the run it belongs to. Ordinary tools
/// ignore it; a sub-agent uses it to inherit trust, budget and cancellation.
#[derive(Clone, Default)]
pub struct ToolContext {
    pub(crate) cancel: CancellationToken,
    pub(crate) provenance: Provenance,
    /// What is left of the run's budget.
    pub(crate) budget: Budget,
    /// How many delegations deep this call is.
    pub(crate) depth: usize,
    pub(crate) spend: Arc<Mutex<Spend>>,
    /// The pools of the batches above this one (see `Meter`).
    pub(crate) pools: Vec<crate::budget::Pool>,
    /// Events from sub-agents, handed to the caller when the call returns.
    pub(crate) events: Arc<Mutex<Vec<crate::agent::Event>>>,
    /// The run's own policy: a sub-agent allows only what this allows too.
    pub(crate) policy: Option<crate::policy::Policy>,
    /// Who the run asks: a sub-agent with no approver of its own asks them.
    pub(crate) approver: Option<Arc<dyn crate::approval::Approver>>,
    /// Set by a `Handoff` tool: the agent that takes the conversation next.
    pub(crate) handoff: HandoffSlot,
    /// Where sub-agents leave long answers for `read_artifact`.
    pub(crate) artifacts: crate::artifacts::Artifacts,
    /// Who sees a sub-agent's events the moment they happen (`ToolContext::watched`).
    pub(crate) watch: Option<Watch>,
}

/// Sees each event of a sub-agent as it happens, not only when it returns.
pub type Watch = Arc<dyn Fn(&crate::agent::Event) + Send + Sync>;

impl ToolContext {
    /// This context, with its sub-agents' events also shown to `watch` live
    /// (a screen showing what a helper is doing right now). They still reach
    /// the caller when the call returns.
    pub fn watched(&self, watch: Watch) -> Self {
        Self { watch: Some(watch), ..self.clone() }
    }

    /// This context with a stop of its own: the returned token stops only what
    /// runs under it, and stopping the run still stops it too.
    pub fn stoppable(&self) -> (Self, CancellationToken) {
        let token = self.cancel.child_token();
        (Self { cancel: token.clone(), ..self.clone() }, token)
    }

    /// Whether the run this call belongs to was stopped.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Put a request to the person this run asks (its approver); no when nobody can answer.
    pub async fn ask_person(&self, request: &crate::approval::ApprovalRequest) -> bool {
        match &self.approver {
            Some(approver) => approver.approve(request).await,
            None => false,
        }
    }
}

impl std::fmt::Debug for ToolContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolContext").field("depth", &self.depth).field("budget", &self.budget).finish_non_exhaustive()
    }
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> &ToolSpec;

    async fn call(&self, args: Value) -> std::result::Result<String, String>;

    /// Called by the loop. The default ignores the context.
    async fn call_in(&self, args: Value, _context: &ToolContext) -> std::result::Result<String, String> {
        self.call(args).await
    }


    /// Words that send this call back to the model unrun, once, before
    /// anything else decides on it: the text it carries for a person reads
    /// like an AI wrote it (`cookie::voice`). The call is answered with
    /// them as an error; the next call carrying the same text (this tool, and
    /// for `app_call` the same app and action) goes through as written.
    fn send_back(&self, _args: &Value) -> Option<String> {
        None
    }

    /// What will actually happen, shown to a person before outbound or destroy.
    fn preview(&self, args: &Value) -> String {
        format!("{} {}", self.spec().name, args)
    }

    /// This one call as the policy must judge it, when the tool does many
    /// different things behind one name (an app's actions: label, draft, send,
    /// delete). The returned spec keeps the tool's name and gives this call's
    /// own effect, the arguments that choose who, where or how much, and a
    /// description of its own so earned trust is counted per action, never
    /// for the whole tool. `None` (the default): the tool's own spec.
    fn judged(&self, _args: &Value) -> Option<ToolSpec> {
        None
    }

    /// The same call again is a new act with its own result: running the tests
    /// after a fix, reading a file after an edit, restarting a server. Such a
    /// call is never answered from an earlier one, and what stops a loop is the
    /// same call giving the same result, not the call coming back. Only for
    /// work that stays inside the agent's own folder or machine: a send, a
    /// payment or a change to the person's things must stay `false`.
    fn repeatable(&self, _args: &Value) -> bool {
        false
    }
}

/// The spec a call is judged by: its own (`Tool::judged`), else the tool's.
pub(crate) fn judged_spec(tool: &dyn Tool, args: &Value) -> ToolSpec {
    tool.judged(args).filter(|s| s.name == tool.spec().name).unwrap_or_else(|| tool.spec().clone())
}

type PreviewFn = Box<dyn Fn(&Value) -> String + Send + Sync>;

pub struct FnTool<F, Fut> {
    spec: ToolSpec,
    f: F,
    preview: Option<PreviewFn>,
    repeatable: bool,
    _fut: PhantomData<fn() -> Fut>,
}

/// Turn an async function into a tool.
pub fn tool<F, Fut>(name: &str, description: &str, schema: Value, effect: Effect, f: F) -> FnTool<F, Fut>
where
    F: Fn(Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = std::result::Result<String, String>> + Send + 'static,
{
    FnTool {
        spec: ToolSpec {
            name: name.to_string(),
            description: description.to_string(),
            schema,
            effect,
            guarded_args: Vec::new(),
            parallel_safe: false,
            delegates: false,
            foreign: false,
        },
        f,
        preview: None,
        repeatable: false,
        _fut: PhantomData,
    }
}

impl<F, Fut> FnTool<F, Fut> {
    pub fn guard(mut self, arg: &str) -> Self {
        self.spec.guarded_args.push(arg.to_string());
        self
    }

    pub fn parallel_safe(mut self) -> Self {
        self.spec.parallel_safe = true;
        self
    }

    /// The same call may be made again and runs again (`Tool::repeatable`).
    pub fn repeatable(mut self) -> Self {
        self.repeatable = true;
        self
    }

    pub fn with_preview(mut self, preview: impl Fn(&Value) -> String + Send + Sync + 'static) -> Self {
        self.preview = Some(Box::new(preview));
        self
    }
}

#[async_trait]
impl<F, Fut> Tool for FnTool<F, Fut>
where
    F: Fn(Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = std::result::Result<String, String>> + Send + 'static,
{
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    async fn call(&self, args: Value) -> std::result::Result<String, String> {
        (self.f)(args).await
    }

    fn preview(&self, args: &Value) -> String {
        match &self.preview {
            Some(preview) => preview(args),
            None => format!("{} {}", self.spec.name, args),
        }
    }

    fn repeatable(&self, _args: &Value) -> bool {
        self.repeatable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn send_email() -> impl Tool {
        tool("send_email", "Send an email", json!({"type": "object"}), Effect::Outbound, |args| async move {
            Ok(format!("sent to {}", args["to"]))
        })
        .guard("to")
        .with_preview(|args| format!("Send an email to {} saying {}", args["to"], args["body"]))
    }

    #[test]
    fn effect_classes_that_need_a_person() {
        assert!(!Effect::Read.needs_person());
        assert!(!Effect::Write.needs_person());
        assert!(Effect::Outbound.needs_person());
        assert!(Effect::Destroy.needs_person());
    }

    #[tokio::test]
    async fn a_function_becomes_a_tool() {
        let t = send_email();
        assert_eq!(t.spec().name, "send_email");
        assert_eq!(t.spec().guarded_args, vec!["to".to_string()]);
        assert!(!t.spec().parallel_safe);
        assert_eq!(t.call(json!({"to": "anna@x.com"})).await.unwrap(), "sent to \"anna@x.com\"");
        assert_eq!(t.preview(&json!({"to": "anna@x.com", "body": "hi"})), "Send an email to \"anna@x.com\" saying \"hi\"");
    }
}
