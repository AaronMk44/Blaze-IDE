//! Asks a local model server which models it has and how much each reads at once, off the
//! UI thread (the Local model dialog's "Find models"). A few lines of HTTP by hand, so
//! Blaze needs no HTTP library for small requests to a server that is normally on the same
//! computer.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::thread;
use std::time::Duration;

use crossbeam_channel::Receiver;

use crate::engine::{self, FoundModel, UrlParts};

const CONNECT: Duration = Duration::from_secs(3);
const ANSWER: Duration = Duration::from_secs(8);
/// More than any real list of models.
const MAX_ANSWER: u64 = 4 * 1024 * 1024;
/// The port of an http:// address that names none.
const HTTP_PORT: u16 = 80;
/// Models asked for their context size; the rest of a longer list are only named.
const MAX_SIZED: usize = 24;

type Answer = Result<Vec<FoundModel>, String>;

#[derive(Default)]
pub struct ModelLister {
    /// The address asked, and where its answer arrives.
    pending: Option<(String, Receiver<Answer>)>,
}

impl ModelLister {
    /// Ask `url` for its models. An earlier question still waiting is dropped.
    pub fn ask(&mut self, ctx: &egui::Context, url: String) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let ctx = ctx.clone();
        let asked = url.clone();
        let spawned = thread::Builder::new()
            .name("blaze-local-models".into())
            .spawn(move || {
                let _ = tx.send(fetch(&asked));
                ctx.request_repaint();
            });
        self.pending = spawned.is_ok().then_some((url, rx));
    }

    /// The address asked and its answer, once it is in.
    pub fn poll(&mut self) -> Option<(String, Answer)> {
        let (_, rx) = self.pending.as_ref()?;
        let answer = match rx.try_recv() {
            Ok(answer) => answer,
            Err(crossbeam_channel::TryRecvError::Empty) => return None,
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                Err("The list of models couldn't be read.".to_owned())
            }
        };
        let (url, _) = self.pending.take()?;
        Some((url, answer))
    }
}

fn fetch(url: &str) -> Answer {
    let parts = engine::split_url(url)
        .ok_or_else(|| "The address must look like http://127.0.0.1:11434.".to_owned())?;
    if parts.https {
        return Err(
            "Blaze can only list the models of an http:// address. Type the model's name instead."
                .to_owned(),
        );
    }
    let unreachable = |e: io::Error| format!("Couldn't reach {url} ({e}). Is Ollama running?");
    let answer = ask(&parts, &engine::models_request(&parts)).map_err(unreachable)?;
    let names = engine::models_in(&answer)?;
    Ok(names
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            // A size that can't be read is just not known.
            let context = (i < MAX_SIZED)
                .then(|| ask(&parts, &engine::show_request(&parts, &name)).ok())
                .flatten()
                .and_then(|answer| engine::context_in(&answer));
            FoundModel { name, context }
        })
        .collect())
}

/// Send one request and read the whole answer (the server closes the connection after it).
fn ask(url: &UrlParts<'_>, request: &str) -> io::Result<Vec<u8>> {
    let mut stream = connect(url.host, url.port.unwrap_or(HTTP_PORT))?;
    stream.set_read_timeout(Some(ANSWER))?;
    stream.set_write_timeout(Some(ANSWER))?;
    stream.write_all(request.as_bytes())?;
    let mut answer = Vec::new();
    stream.take(MAX_ANSWER).read_to_end(&mut answer)?;
    Ok(answer)
}

/// The first of the host's addresses that answers.
fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "the name has no address");
    for addr in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, CONNECT) {
            Ok(stream) => return Ok(stream),
            Err(e) => last = e,
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A server that answers the list of models with `tags`, and each question about one
    /// model with `show`, until `requests` have been answered.
    fn serve(tags: &'static str, show: &'static str, requests: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for _ in 0..requests {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0u8; 1024];
                let n = stream.read(&mut request).unwrap();
                let response = if request[..n].starts_with(b"GET /api/tags HTTP/1.0\r\n") {
                    tags
                } else {
                    assert!(request[..n].starts_with(b"POST /api/show HTTP/1.0\r\n"));
                    show
                };
                stream.write_all(response.as_bytes()).unwrap();
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    const TAGS: &str = "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{\"models\":[{\"name\":\"flint-1.1:latest\"}]}";

    #[test]
    fn fetch_lists_a_servers_models_with_their_context_size() {
        let url = serve(
            TAGS,
            "HTTP/1.0 200 OK\r\n\r\n{\"model_info\":{\"flint.context_length\":262144}}",
            2,
        );
        assert_eq!(
            fetch(&url).unwrap(),
            [FoundModel {
                name: "flint-1.1".into(),
                context: Some(262_144)
            }]
        );
    }

    #[test]
    fn a_model_whose_size_cannot_be_read_is_still_listed() {
        let url = serve(TAGS, "HTTP/1.0 404 Not Found\r\n\r\n{}", 2);
        assert_eq!(
            fetch(&url).unwrap(),
            [FoundModel {
                name: "flint-1.1".into(),
                context: None
            }]
        );
    }

    #[test]
    fn fetch_says_when_nothing_listens() {
        // Bind then drop, so the port is free and nothing answers on it.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let error = fetch(&format!("http://127.0.0.1:{port}")).unwrap_err();
        assert!(error.contains("Couldn't reach"), "{error}");
    }

    #[test]
    fn fetch_does_not_try_https() {
        assert!(
            fetch("https://models.example.com")
                .unwrap_err()
                .contains("http://")
        );
    }
}
