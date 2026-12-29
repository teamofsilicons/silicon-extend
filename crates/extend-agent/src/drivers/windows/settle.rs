//! `--settle`: after an action, wait until the screen stops changing and answer with what is on it,
//! so a Silicon needs no second command to look.

use std::time::{Duration, Instant};

use extend_driver::Output;
use serde_json::{Value, json};

use super::commands::{Action, FindAction, Refusal, VALUE_FLAGS, parse_u64};
use crate::drivers::args;

/// The device engine's own defaults (its `stable-capture.ts`).
const QUIET_MS: u64 = 500;
const TIMEOUT_MS: u64 = 10_000;

/// How long the screen must stay the same, and how long to wait for that.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settle {
    pub quiet: Duration,
    pub timeout: Duration,
}

/// What `--settle` asks for. Commands that only look have nothing to wait for and ignore it.
pub fn wanted(action: &Action, raw_args: &[String]) -> Result<Option<Settle>, Refusal> {
    let p = args::parse(raw_args, VALUE_FLAGS);
    let acts = matches!(
        action,
        Action::Click { .. }
            | Action::Hover(_)
            | Action::Focus(_)
            | Action::Fill { .. }
            | Action::Type(_)
            | Action::Scroll { .. }
            | Action::Open { .. }
            | Action::Close { .. }
            | Action::Find {
                action: FindAction::Click | FindAction::Focus | FindAction::Fill(_),
                ..
            }
    );
    if !p.has("--settle") || !acts {
        return Ok(None);
    }
    let ms = |flag: &str, default: u64| p.value(flag).map_or(Ok(default), |v| parse_u64(v, flag));
    Ok(Some(Settle {
        quiet: Duration::from_millis(ms("--settle-quiet", QUIET_MS)?),
        timeout: Duration::from_millis(ms("--timeout", TIMEOUT_MS)?),
    }))
}

/// Tells when the screen has read the same for long enough.
pub struct Quiet {
    needed: Duration,
    seen: Option<(String, Instant)>,
}

impl Quiet {
    pub fn new(needed: Duration) -> Self {
        Self { needed, seen: None }
    }

    /// The screen reads `text` at `now`.
    pub fn reached(&mut self, text: &str, now: Instant) -> bool {
        match &self.seen {
            Some((seen, since)) if seen == text => now.duration_since(*since) >= self.needed,
            _ => {
                self.seen = Some((text.to_owned(), now));
                false
            }
        }
    }
}

/// The action's answer with the screen after it. `screen` is that snapshot's data and text, or why
/// there is none: the action succeeded either way.
pub fn answer(
    mut out: Output,
    s: Settle,
    settled: bool,
    waited: Duration,
    screen: Result<(Value, String), String>,
) -> Output {
    let mut settle = json!({
        "settled": settled,
        "waitedMs": waited.as_millis() as u64,
        "quietMs": s.quiet.as_millis() as u64,
        "timeoutMs": s.timeout.as_millis() as u64,
    });
    let mut lines = vec![
        out.text.take().unwrap_or_default(),
        format!(
            "{} after {} ms",
            if settled { "settled" } else { "not settled" },
            waited.as_millis()
        ),
    ];
    match screen {
        Ok((data, text)) => {
            settle["snapshot"] = data;
            lines.push(text);
        }
        Err(why) => {
            settle["hint"] = json!(why);
            lines.push(format!("hint: {why}"));
        }
    }
    if out.output.is_object() {
        out.output["settle"] = settle;
    }
    out.text = Some(lines.join("\n"));
    out
}

#[cfg(test)]
mod tests {
    use super::super::commands::parse;
    use super::*;

    fn asked(command: &str, tokens: &[&str]) -> Result<Option<Settle>, Refusal> {
        let tokens: Vec<String> = tokens.iter().map(|t| (*t).to_owned()).collect();
        wanted(&parse(command, &tokens).unwrap(), &tokens)
    }

    #[test]
    fn settle_belongs_to_commands_that_act() {
        let default = Settle {
            quiet: Duration::from_millis(500),
            timeout: Duration::from_secs(10),
        };
        for (command, tokens) in [
            ("click", &["@e3", "--settle"][..]),
            ("fill", &["@e3", "hello", "--settle"]),
            ("scroll", &["down", "--settle"]),
            ("open", &["Notepad", "--settle"]),
            ("find", &["Save", "click", "--settle"]),
        ] {
            assert_eq!(asked(command, tokens).unwrap(), Some(default), "{command}");
        }
        assert_eq!(asked("click", &["@e3"]).unwrap(), None);
        assert_eq!(asked("snapshot", &["--settle"]).unwrap(), None);
        assert_eq!(asked("find", &["Save", "--settle"]).unwrap(), None);
        // Text after `--` is typed, not obeyed.
        assert_eq!(asked("type", &["--", "--settle"]).unwrap(), None);
        assert_eq!(
            asked("click", &["@e3", "--settle", "--settle-quiet", "200", "--timeout=3000"]).unwrap(),
            Some(Settle {
                quiet: Duration::from_millis(200),
                timeout: Duration::from_secs(3)
            })
        );
        assert_eq!(
            asked("click", &["@e3", "--settle", "--timeout", "soon"])
                .unwrap_err()
                .code,
            "invalid_args"
        );
    }

    #[test]
    fn the_screen_is_quiet_once_it_reads_the_same_for_long_enough() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut quiet = Quiet::new(Duration::from_millis(500));
        assert!(!quiet.reached("Loading", at(0)));
        assert!(!quiet.reached("Loading", at(400)));
        assert!(!quiet.reached("Done", at(600)));
        assert!(!quiet.reached("Done", at(1000)));
        assert!(quiet.reached("Done", at(1100)));
    }

    #[test]
    fn the_answer_holds_the_action_and_the_screen() {
        let s = Settle {
            quiet: Duration::from_millis(500),
            timeout: Duration::from_secs(10),
        };
        let done = || Output::ok(json!({"ref": "@e3"}), "Clicked @e3");
        let waited = Duration::from_millis(612);
        let out = answer(
            done(),
            s,
            true,
            waited,
            Ok((json!({"nodes": []}), "@e1 [button] \"Save\"".into())),
        );
        assert_eq!(
            out.text.as_deref(),
            Some("Clicked @e3\nsettled after 612 ms\n@e1 [button] \"Save\"")
        );
        assert_eq!(out.output["ref"], "@e3");
        assert_eq!(out.output["settle"]["snapshot"], json!({"nodes": []}));
        let out = answer(done(), s, false, waited, Err("No window is open.".into()));
        assert!(out.ok);
        assert_eq!(out.output["settle"]["hint"], "No window is open.");
    }
}
