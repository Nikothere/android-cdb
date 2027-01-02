//! `!/whisper @Nickname text`: a message only the people it names are sent.
//!
//! What is said in a group goes through everybody in it, so a line marked
//! "private" would be private only until somebody took the mark out of their
//! own build. A whisper does not go into the group at all: it is handed to each
//! of its readers over a direct connection, which is encrypted and says for
//! certain who is at the other end. Nobody else learns there was one, and that
//! goes for administrators and CSAP as well.
//!
//! It is taken only from somebody who is in the same group, and only while they
//! are not timed out (see `net::hear_whisper`). A build before 2.3 does not
//! answer, and the sender is told it did not get there.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_lite::future::Boxed;
use iroh::endpoint::Connection;
use iroh::protocol::ProtocolHandler;
use iroh::{Endpoint, NodeId, PublicKey};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};

use crate::mentions;

pub const WHISPER_ALPN: &[u8] = b"cdb/whisper/1";

const COMMAND: &str = "!/whisper";
/// Most people one whisper goes to.
pub const MAX_READERS: usize = 16;
const MAX_REQUEST: usize = 16 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
/// How many may wait for the network task at once.
const INBOX: usize = 32;

/// What goes over the connection. Who it is from is the connection's to say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Whisper {
    /// The group both are in, by its topic.
    pub topic: String,
    pub nickname: String,
    pub nick_color: u32,
    pub role: String,
    /// Who else was sent it, by nickname.
    pub others: Vec<String>,
    pub text: String,
}

/// One that has come, waiting for a yes or a no.
#[derive(Debug)]
pub struct Incoming {
    pub from: PublicKey,
    pub whisper: Whisper,
    pub taken: oneshot::Sender<bool>,
}

/// Where whispers come in.
#[derive(Debug, Clone)]
pub struct Inbox(mpsc::Sender<Incoming>);

impl Inbox {
    pub fn open() -> (Self, mpsc::Receiver<Incoming>) {
        let (tx, rx) = mpsc::channel(INBOX);
        (Self(tx), rx)
    }

    async fn serve(&self, conn: Connection) -> Result<()> {
        let from = conn.remote_node_id()?;
        let (mut send, mut recv) = tokio::time::timeout(TIMEOUT, conn.accept_bi()).await??;
        let raw = tokio::time::timeout(TIMEOUT, recv.read_to_end(MAX_REQUEST)).await??;
        let whisper = serde_json::from_slice(&raw).context("malformed whisper")?;
        let (taken, answer) = oneshot::channel();
        // Full is a no: nobody writes that fast.
        let put = self.0.try_send(Incoming { from, whisper, taken }).is_ok();
        let yes = put && tokio::time::timeout(TIMEOUT, answer).await.is_ok_and(|yes| yes == Ok(true));
        send.write_all(&[u8::from(yes)]).await?;
        send.finish()?;
        let _ = tokio::time::timeout(TIMEOUT, conn.closed()).await;
        Ok(())
    }
}

impl ProtocolHandler for Inbox {
    fn accept(&self, conn: Connection) -> Boxed<Result<()>> {
        let inbox = self.clone();
        Box::pin(async move { inbox.serve(conn).await })
    }
}

/// Hands a whisper to one reader. An error is one that was not taken.
pub async fn send(endpoint: &Endpoint, to: NodeId, whisper: &Whisper) -> Result<()> {
    tokio::time::timeout(TIMEOUT, async {
        let conn = endpoint.connect(to, WHISPER_ALPN).await?;
        let (mut send, mut recv) = conn.open_bi().await?;
        send.write_all(&serde_json::to_vec(whisper)?).await?;
        send.finish()?;
        let answer = recv.read_to_end(1).await?;
        conn.close(0u32.into(), b"");
        if answer != [1] {
            bail!("refused");
        }
        Ok(())
    })
    .await?
}

// ---------------------------------------------------------------------------
// The command
// ---------------------------------------------------------------------------

/// What follows the command, if that is what the line is.
pub fn command(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix(COMMAND)?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim_start())
}

/// The command as it is typed for these readers, ready for the text.
pub fn prefill(readers: &str) -> String {
    format!("{COMMAND} {readers} ")
}

/// Nicknames as the command takes them.
pub fn readers<'a>(nicks: impl IntoIterator<Item = &'a str>) -> String {
    nicks.into_iter().map(|nick| format!("@{nick}")).collect::<Vec<_>>().join(" ")
}

/// Splits what follows the command into the readers named and the rest.
///
/// A nickname may hold spaces, so it is recognised by being one of `known`, the
/// longest first. The first may go without its "@"; the others need it, or a
/// text that begins with somebody's name would be sent to them too.
fn split<'a, 'k>(rest: &'a str, known: &'k [String]) -> (Vec<&'k str>, &'a str) {
    let mut named: Vec<&str> = Vec::new();
    let mut rest = rest.trim_start();
    loop {
        let name = match rest.strip_prefix('@') {
            Some(name) => name,
            None if named.is_empty() => rest,
            None => break,
        };
        let found = known
            .iter()
            .filter_map(|nick| Some((nick, mentions::starts_with_ci(name, nick).filter(|len| *len > 0)?)))
            .filter(|(_, len)| name[*len..].starts_with(|c: char| c.is_whitespace() || c == ','))
            .max_by_key(|(_, len)| *len);
        let Some((nick, len)) = found else { break };
        if !named.iter().any(|known| mentions::same_nick(known, nick)) {
            named.push(nick);
        }
        rest = name[len..].trim_start_matches(|c: char| c.is_whitespace() || c == ',');
    }
    (named, rest)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Nobody in the group goes by what was written.
    NoReader,
    NoText,
}

/// Whom a whisper is for, and what it says.
pub fn parse<'a, 'k>(rest: &'a str, known: &'k [String]) -> Result<(Vec<&'k str>, &'a str), Trouble> {
    // So that a name with nothing after it is still read as one.
    let padded = format!("{} ", rest.trim_end());
    if split(&padded, known).0.is_empty() {
        return Err(Trouble::NoReader);
    }
    let (named, text) = split(rest, known);
    if named.is_empty() || text.trim().is_empty() {
        return Err(Trouble::NoText);
    }
    Ok((named, text.trim()))
}

/// The nickname being typed at the end of a whisper: where it starts, and what
/// there is of it. `None` once the text has begun.
pub fn trailing<'a>(line: &'a str, known: &[String]) -> Option<(usize, &'a str)> {
    let rest = command(line)?;
    // Right after the command, with no space yet, there is nothing to offer.
    if line.trim_start() == COMMAND {
        return None;
    }
    let (named, rest) = split(rest, known);
    let at = line.len() - rest.len();
    match rest.strip_prefix('@') {
        Some(name) => Some((at, name)),
        None if named.is_empty() => Some((at, rest)),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Vec<String> {
        ["Ann", "Ann Lee", "Борис", "x"].map(String::from).to_vec()
    }

    #[test]
    fn the_command_is_told_from_text() {
        assert_eq!(command("!/whisper @Ann hi"), Some("@Ann hi"));
        assert_eq!(command("!/whisper"), Some(""));
        assert_eq!(command("!/whispering"), None);
        assert_eq!(command("say !/whisper"), None);
    }

    #[test]
    fn one_or_several_are_named_before_the_text() {
        let known = known();
        for (line, who, text) in [
            ("@Ann hello", vec!["Ann"], "hello"),
            ("ann hello", vec!["Ann"], "hello"),
            ("@Ann Lee hello", vec!["Ann Lee"], "hello"),
            ("@Ann @борис  привет всем", vec!["Ann", "Борис"], "привет всем"),
            ("Борис, @Ann Lee, @x hi", vec!["Борис", "Ann Lee", "x"], "hi"),
            ("@Ann @ann twice", vec!["Ann"], "twice"),
            // Without its "@" a second name is the text's own.
            ("@Ann Борис опоздал", vec!["Ann"], "Борис опоздал"),
            ("@Ann @nobody hi", vec!["Ann"], "@nobody hi"),
        ] {
            assert_eq!(parse(line, &known), Ok((who, text)), "{line}");
        }
    }

    #[test]
    fn what_is_missing_is_said() {
        let known = known();
        assert_eq!(parse("", &known), Err(Trouble::NoReader));
        assert_eq!(parse("@nobody hi", &known), Err(Trouble::NoReader));
        assert_eq!(parse("Anna hi", &known), Err(Trouble::NoReader));
        assert_eq!(parse("@Ann", &known), Err(Trouble::NoText));
        assert_eq!(parse("@Ann @Борис ", &known), Err(Trouble::NoText));
    }

    #[test]
    fn nicknames_are_offered_until_the_text_begins() {
        let known = known();
        let query = |line: &'static str| trailing(line, &known).map(|(at, query)| (&line[..at], query));
        assert_eq!(query("!/whisper"), None);
        assert_eq!(query("!/whisper "), Some(("!/whisper ", "")));
        assert_eq!(query("!/whisper бо"), Some(("!/whisper ", "бо")));
        assert_eq!(query("!/whisper @An"), Some(("!/whisper ", "An")));
        assert_eq!(query("!/whisper @Ann @б"), Some(("!/whisper @Ann ", "б")));
        assert_eq!(query("!/whisper @Ann hel"), None);
        assert_eq!(query("hello @An"), None);
    }

    #[test]
    fn an_answer_goes_to_the_same_people() {
        let line = prefill(&readers(["Ann Lee", "Борис"])) + "ok";
        assert_eq!(parse(command(&line).unwrap(), &known()), Ok((vec!["Ann Lee", "Борис"], "ok")));
    }
}
