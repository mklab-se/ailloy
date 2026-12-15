//! Line-based prompts for the configuration flows.
//!
//! Every prompt is a line of text answered with typed text and Enter. There is no raw mode
//! and no key handling, so prompts behave the same in every shell and terminal.

use std::io::{self, IsTerminal, Write};

use anyhow::{Context, Result, bail};

/// The user ended a prompt without answering (end of input).
///
/// Flows treat it as "stop, change nothing".
#[derive(Debug, thiserror::Error)]
#[error("cancelled")]
pub(crate) struct Cancelled;

/// Where answers come from, one line at a time.
///
/// A trait instead of `BufRead` so the stdin source takes the lock per line: a held
/// `StdinLock` would make the futures of the public async functions non-`Send`.
pub(crate) trait LineSource {
    /// Append the next line to `buf`, returning 0 at the end of input.
    fn next_line(&mut self, buf: &mut String) -> io::Result<usize>;
}

impl LineSource for io::Stdin {
    fn next_line(&mut self, buf: &mut String) -> io::Result<usize> {
        self.read_line(buf)
    }
}

#[cfg(test)]
impl LineSource for io::Cursor<String> {
    fn next_line(&mut self, buf: &mut String) -> io::Result<usize> {
        io::BufRead::read_line(self, buf)
    }
}

/// Asks questions as plain lines of text.
pub(crate) struct Prompter<R: LineSource, W: Write> {
    reader: R,
    writer: W,
    interactive: bool,
    /// Read secrets with terminal echo off. Only possible on a real terminal.
    hidden_secrets: bool,
}

impl Prompter<io::Stdin, io::Stdout> {
    /// Prompts on the process's own terminal, interactive only when stdin and stdout both are one.
    pub(crate) fn stdio() -> Self {
        Prompter {
            reader: io::stdin(),
            writer: io::stdout(),
            interactive: io::stdin().is_terminal() && io::stdout().is_terminal(),
            hidden_secrets: true,
        }
    }
}

#[cfg(test)]
impl Prompter<io::Cursor<String>, Vec<u8>> {
    /// An interactive prompter answering from `input`.
    pub(crate) fn scripted(input: &str) -> Self {
        Prompter {
            reader: io::Cursor::new(input.to_string()),
            writer: Vec::new(),
            interactive: true,
            hidden_secrets: false,
        }
    }

    /// A prompter in a context where nobody can answer.
    pub(crate) fn non_interactive() -> Self {
        Prompter {
            interactive: false,
            ..Self::scripted("")
        }
    }

    /// Everything printed so far.
    pub(crate) fn output(&self) -> String {
        String::from_utf8(self.writer.clone()).unwrap()
    }
}

impl<R: LineSource, W: Write> Prompter<R, W> {
    pub(crate) fn is_interactive(&self) -> bool {
        self.interactive
    }

    /// Print a line.
    pub(crate) fn say(&mut self, line: impl std::fmt::Display) -> Result<()> {
        writeln!(self.writer, "{line}")?;
        Ok(())
    }

    /// Print `prompt` and read one trimmed line.
    fn ask(&mut self, prompt: &str) -> Result<String> {
        self.ensure_interactive(prompt)?;
        write!(self.writer, "{prompt}")?;
        self.writer.flush()?;
        let mut line = String::new();
        let read = self
            .reader
            .next_line(&mut line)
            .context("failed to read the answer from stdin")?;
        if read == 0 {
            // The cursor is still on the prompt's line.
            self.say("")?;
            return Err(Cancelled.into());
        }
        Ok(line.trim().to_string())
    }

    fn ensure_interactive(&self, prompt: &str) -> Result<()> {
        if !self.interactive {
            bail!(
                "cannot ask \"{}\" without a terminal; pass the value as a flag instead",
                prompt.trim()
            );
        }
        Ok(())
    }

    /// Ask for a required value. With a default, a bare Enter takes it.
    pub(crate) fn text(&mut self, label: &str, default: Option<&str>) -> Result<String> {
        let prompt = match default {
            Some(d) => format!("{label} ({d}): "),
            None => format!("{label}: "),
        };
        loop {
            let answer = self.ask(&prompt)?;
            match (answer.is_empty(), default) {
                (false, _) => return Ok(answer),
                (true, Some(d)) => return Ok(d.to_string()),
                (true, None) => self.say("  A value is needed here.")?,
            }
        }
    }

    /// Ask for an optional value: Enter keeps the current one, `-` clears it.
    pub(crate) fn optional(
        &mut self,
        label: &str,
        current: Option<&str>,
    ) -> Result<Option<String>> {
        let prompt = match current {
            Some(c) => format!("{label} ({c}, - to clear): "),
            None => format!("{label} (optional): "),
        };
        Ok(match self.ask(&prompt)?.as_str() {
            "" => current.map(str::to_string),
            "-" => None,
            answer => Some(answer.to_string()),
        })
    }

    /// Ask for one of `options` by number (or by its exact name), returning its index.
    pub(crate) fn choose(
        &mut self,
        label: &str,
        options: &[String],
        default: Option<usize>,
    ) -> Result<usize> {
        self.ensure_interactive(label)?;
        let colon = if label.ends_with('?') { "" } else { ":" };
        self.say(format_args!("{label}{colon}"))?;
        self.numbered(options)?;
        let count = options.len();
        let prompt = match default {
            Some(d) => format!("Choose [1-{count}] ({}): ", d + 1),
            None => format!("Choose [1-{count}]: "),
        };
        loop {
            let answer = self.ask(&prompt)?;
            if let (true, Some(d)) = (answer.is_empty(), default) {
                return Ok(d);
            }
            if let Some(index) = parse_index(&answer, count) {
                return Ok(index);
            }
            if let Some(index) = options.iter().position(|o| o.eq_ignore_ascii_case(&answer)) {
                return Ok(index);
            }
            self.say(format_args!("  Enter a number between 1 and {count}."))?;
        }
    }

    /// Print `items` as a numbered list.
    pub(crate) fn numbered(&mut self, items: &[String]) -> Result<()> {
        let width = items.len().to_string().len();
        for (i, item) in items.iter().enumerate() {
            self.say(format_args!("  {:>width$}) {item}", i + 1))?;
        }
        Ok(())
    }

    /// Ask for any of `count` numbered items: `1,3`, `all`, or Enter for none.
    /// The result is sorted and free of duplicates.
    pub(crate) fn choose_many(&mut self, label: &str, count: usize) -> Result<Vec<usize>> {
        loop {
            let answer = self.ask(&format!("{label}: "))?;
            if answer.is_empty() || answer.eq_ignore_ascii_case("none") {
                return Ok(Vec::new());
            }
            if answer.eq_ignore_ascii_case("all") {
                return Ok((0..count).collect());
            }
            let picked: Option<std::collections::BTreeSet<usize>> = answer
                .split([',', ' '])
                .filter(|part| !part.is_empty())
                .map(|part| parse_index(part, count))
                .collect();
            match picked {
                Some(picked) => return Ok(picked.into_iter().collect()),
                None => self.say(format_args!(
                    "  Enter numbers between 1 and {count}, like 1,3, or all."
                ))?,
            }
        }
    }

    /// Ask a yes/no question. A bare Enter takes the default.
    pub(crate) fn confirm(&mut self, label: &str, default: bool) -> Result<bool> {
        let hint = if default { "[Y/n]" } else { "[y/N]" };
        loop {
            let answer = self.ask(&format!("{label} {hint}: "))?;
            match answer.to_ascii_lowercase().as_str() {
                "" => return Ok(default),
                "y" | "yes" => return Ok(true),
                "n" | "no" => return Ok(false),
                _ => self.say("  Answer y or n.")?,
            }
        }
    }

    /// Ask for a secret, without echoing it when on a real terminal.
    pub(crate) fn secret(&mut self, label: &str) -> Result<String> {
        if !self.hidden_secrets {
            return self.text(label, None);
        }
        self.ensure_interactive(label)?;
        loop {
            write!(self.writer, "{label} (hidden): ")?;
            self.writer.flush()?;
            let secret = match rpassword::read_password() {
                Ok(secret) => secret.trim().to_string(),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::UnexpectedEof | io::ErrorKind::Interrupted
                    ) =>
                {
                    return Err(Cancelled.into());
                }
                Err(e) => return Err(e).context("failed to read the secret from the terminal"),
            };
            if !secret.is_empty() {
                return Ok(secret);
            }
            self.say("  A value is needed here.")?;
        }
    }
}

/// Parse a 1-based number into a 0-based index below `count`.
fn parse_index(answer: &str, count: usize) -> Option<usize> {
    let n: usize = answer.parse().ok()?;
    (1..=count).contains(&n).then(|| n - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scripted(input: &str) -> Prompter<io::Cursor<String>, Vec<u8>> {
        Prompter::scripted(input)
    }

    fn options(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    fn is_cancelled<T>(result: Result<T>) -> bool {
        matches!(result, Err(e) if e.downcast_ref::<Cancelled>().is_some())
    }

    #[test]
    fn choose_accepts_a_number() {
        let mut p = scripted("2\n");
        let picked = p.choose("Pick", &options(&["a", "b", "c"]), None).unwrap();
        assert_eq!(picked, 1);
        let out = p.output();
        assert!(out.contains("  1) a\n"), "{out}");
        assert!(out.contains("Choose [1-3]: "), "{out}");
    }

    #[test]
    fn choose_accepts_an_option_name() {
        let mut p = scripted("OpenAI\n");
        let picked = p
            .choose("Provider", &options(&["anthropic", "openai"]), None)
            .unwrap();
        assert_eq!(picked, 1);
    }

    #[test]
    fn choose_bare_enter_takes_the_default() {
        let mut p = scripted("\n");
        assert_eq!(p.choose("Pick", &options(&["a", "b"]), Some(0)).unwrap(), 0);
        assert!(p.output().contains("Choose [1-2] (1): "));
    }

    #[test]
    fn choose_asks_again_on_invalid_input() {
        let mut p = scripted("x\n9\n0\n\n2\n");
        assert_eq!(
            p.choose("Pick", &options(&["a", "b", "c"]), None).unwrap(),
            1
        );
        assert!(p.output().contains("between 1 and 3"));
    }

    #[test]
    fn crlf_and_spaces_are_trimmed() {
        assert_eq!(
            scripted("  hello \r\n").text("Name", None).unwrap(),
            "hello"
        );
        let picked = scripted("2\r\n").choose("Pick", &options(&["a", "b"]), None);
        assert_eq!(picked.unwrap(), 1);
        assert!(!scripted("n\r\n").confirm("Sure?", true).unwrap());
    }

    #[test]
    fn end_of_input_cancels_every_prompt() {
        assert!(is_cancelled(scripted("").text("Name", None)));
        assert!(is_cancelled(scripted("").text("Name", Some("x"))));
        assert!(is_cancelled(scripted("").optional("Alias", None)));
        assert!(is_cancelled(scripted("").choose(
            "Pick",
            &options(&["a"]),
            Some(0)
        )));
        assert!(is_cancelled(scripted("").choose_many("Which?", 2)));
        assert!(is_cancelled(scripted("").confirm("Sure?", true)));
        assert!(is_cancelled(scripted("").secret("Key")));
    }

    #[test]
    fn confirm_understands_defaults_and_words() {
        assert!(scripted("\n").confirm("Sure?", true).unwrap());
        assert!(!scripted("\n").confirm("Sure?", false).unwrap());
        assert!(!scripted("n\n").confirm("Sure?", true).unwrap());
        assert!(scripted("maybe\nYES\n").confirm("Sure?", false).unwrap());
        let mut p = scripted("\n");
        p.confirm("Sure?", true).unwrap();
        assert!(p.output().contains("Sure? [Y/n]: "));
    }

    #[test]
    fn choose_many_parses_lists_all_and_none() {
        assert_eq!(scripted("1, 3\n").choose_many("?", 4).unwrap(), [0, 2]);
        assert_eq!(scripted("3,1,3\n").choose_many("?", 4).unwrap(), [0, 2]);
        assert_eq!(scripted("all\n").choose_many("?", 3).unwrap(), [0, 1, 2]);
        assert!(scripted("\n").choose_many("?", 4).unwrap().is_empty());
        assert_eq!(scripted("1,9\n2\n").choose_many("?", 4).unwrap(), [1]);
    }

    #[test]
    fn optional_keeps_clears_and_replaces() {
        let ask = |input: &str, default| scripted(input).optional("Alias", default).unwrap();
        assert_eq!(ask("\n", Some("x")), Some("x".to_string()));
        assert_eq!(ask("-\n", Some("x")), None);
        assert_eq!(ask("y\n", Some("x")), Some("y".to_string()));
        assert_eq!(ask("\n", None), None);
    }

    #[test]
    fn text_needs_a_value_when_there_is_no_default() {
        assert_eq!(scripted("\nfoo\n").text("Model", None).unwrap(), "foo");
        assert_eq!(scripted("\n").text("Model", Some("bar")).unwrap(), "bar");
    }

    #[test]
    fn prompting_without_a_terminal_is_an_error_not_a_hang() {
        let mut p = Prompter::non_interactive();
        let err = p.confirm("Sure?", true).unwrap_err().to_string();
        assert!(err.contains("terminal"), "{err}");
    }
}
