//! What a conversation is made of: turns, tool calls, plans, and the
//! requests still waiting on the agent.

use super::*;
pub(crate) use crate::engine::model::*;

/// How the built-in terminal server is recorded when you turn it off.
pub(crate) const BUILTIN_TERMINAL: &str = "builtin:kkode-terminal";

pub(crate) const FADE: usize = 28;

/// Code blocks and diffs longer than this many lines start folded, showing
/// the first `FOLD_PREVIEW`.
pub(crate) const FOLD_AT: usize = 14;
pub(crate) const FOLD_PREVIEW: usize = 8;
/// Expansion keys for folded diffs and code blocks, above the ranges steps use.
pub(crate) const DIFF_FOLD: usize = 2_000_000;
pub(crate) const CODE_FOLD: usize = 3_000_000;

/// A chip in the prompt: its text token, and what it stands for.
#[derive(Clone)]
pub(crate) struct Mention {
    pub(crate) token: String,
    pub(crate) kind: Kind,
    /// A file or folder's absolute path, a chat's title, a skill or
    /// command's name, or an image's name.
    pub(crate) target: String,
    /// A chat's transcript, or a skill's instructions.
    pub(crate) text: Option<String>,
    /// A pasted or dropped image.
    pub(crate) image: Option<Attachment>,
}

impl Mention {
    /// A picked skill or command: it shows as its bare name, and the agent
    /// reads it as `/name`.
    pub(crate) fn command(kind: Kind, name: &str, text: Option<String>) -> Self {
        Self { token: marked(name), kind, target: name.to_string(), text, image: None }
    }

    /// An image: it shows as its name, and the agent reads `[name]`.
    pub(crate) fn image(image: Attachment) -> Self {
        Self { token: marked(&image.name()), kind: Kind::File, target: image.name(), text: None, image: Some(image) }
    }

    /// How a skill, command or image token reads in the sent text.
    /// File and chat tokens are rewritten by `expand_mentions` instead.
    pub(crate) fn sent(&self) -> Option<String> {
        if !self.token.starts_with(editor::MARK) {
            None
        } else if self.image.is_some() {
            Some(format!("[{}]", self.target))
        } else {
            Some(format!("/{}", self.target))
        }
    }
}

/// `name` as a token the prompt keeps whole: one MARK at each end.
fn marked(name: &str) -> String {
    format!("{m}{name}{m}", m = editor::MARK)
}

/// Prompt text as it reads outside the box: each skill, command and image
/// token written out as it is sent.
pub(crate) fn plain_prompt(mentions: &[Mention], text: &str) -> String {
    let mut out = text.to_string();
    for m in mentions {
        if let Some(sent) = m.sent() {
            out = out.replace(m.token.as_str(), &sent);
        }
    }
    out.replace(editor::MARK, "")
}

/// The next pasted image's name. Numbers count up through a message, past
/// images whose token was deleted too, so a token never means two images.
pub(crate) fn pasted_image_name(mentions: &[Mention], ext: &str) -> String {
    let last = mentions
        .iter()
        .filter(|m| m.image.is_some())
        .filter_map(|m| m.target.strip_prefix("Pasted image ")?.split('.').next()?.parse::<usize>().ok())
        .max()
        .unwrap_or(0);
    format!("Pasted image {}.{ext}", last + 1)
}

/// Text picked out of the conversation for the next message to quote.
pub(crate) struct Quote {
    pub(crate) turn: usize,
    pub(crate) span: (select::Place, select::Place),
    pub(crate) text: String,
}
