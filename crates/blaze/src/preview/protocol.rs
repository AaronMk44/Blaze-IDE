//! Messages between Blaze and the preview helper, over the helper's stdin and stdout.
//!
//! Each message is one line of JSON, `{"msg": .., "bytes": n}`, followed by n raw bytes
//! (the pixels of a `Reply::Pixels`; zero for everything else).

use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::PreviewKind;
use super::outline::Outline;

/// What to do with a file.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Job {
    /// Its size and format, its PDF page sizes, or its Word/PowerPoint outline.
    Inspect,
    /// Draw an image or SVG with its long side at `long_side` px.
    Draw { long_side: u32 },
    /// Draw PDF page `index` (0-based), `width` px wide.
    Page { index: usize, width: u32 },
    /// Draw a picture inside a Word or PowerPoint file.
    Embedded { entry: String, long_side: u32 },
    /// Draw the picture file `file`, which a Markdown file (the request's path) shows.
    /// The request's kind is the picture's: Image or Svg.
    Linked { file: PathBuf, long_side: u32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub path: PathBuf,
    /// Grows each time the file changes on disk; the helper reads it again for a new one.
    pub version: u64,
    pub kind: PreviewKind,
    pub job: Job,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Reply {
    Info(Info),
    /// Followed by width × height × 4 bytes of RGBA (not premultiplied).
    Pixels {
        width: u32,
        height: u32,
    },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Info {
    Image {
        width: u32,
        height: u32,
        format: String,
    },
    /// Page sizes in PDF points, rotation applied.
    Pdf {
        pages: Vec<[f32; 2]>,
    },
    Outline(Outline),
}

/// The biggest picture ever sent: a 4096 × 8192 PDF page.
pub const MAX_PAYLOAD: usize = 4096 * 8192 * 4;
/// The longest message line. The helper caps an outline well below this; a longer line
/// means something went wrong, and Blaze won't hold it in memory.
pub const MAX_LINE: usize = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Envelope<T> {
    msg: T,
    bytes: usize,
}

pub fn write_message<T: Serialize>(
    out: &mut impl Write,
    msg: &T,
    payload: &[u8],
) -> io::Result<()> {
    let envelope = Envelope {
        msg,
        bytes: payload.len(),
    };
    let mut line = serde_json::to_vec(&envelope).map_err(io::Error::other)?;
    line.push(b'\n');
    out.write_all(&line)?;
    out.write_all(payload)?;
    out.flush()
}

/// `Ok(None)` at a clean end of input.
pub fn read_message<T: DeserializeOwned>(
    input: &mut impl BufRead,
) -> io::Result<Option<(T, Vec<u8>)>> {
    let Some(line) = read_line_capped(input, MAX_LINE)? else {
        return Ok(None);
    };
    let envelope: Envelope<T> =
        serde_json::from_slice(&line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if envelope.bytes > MAX_PAYLOAD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("a message of {} bytes is too big", envelope.bytes),
        ));
    }
    let mut payload = vec![0; envelope.bytes];
    input.read_exact(&mut payload)?;
    Ok(Some((envelope.msg, payload)))
}

/// One line (with its `\n`), refusing lines over `max` bytes. `None` at the end of input.
fn read_line_capped(input: &mut impl BufRead, max: usize) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let mut limited = Read::take(&mut *input, max as u64 + 1);
    if limited.read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    if line.len() > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a message line is too long",
        ));
    }
    Ok(Some(line))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn request(path: &str) -> Request {
        Request {
            path: path.into(),
            version: 3,
            kind: PreviewKind::Image,
            job: Job::Draw { long_side: 512 },
        }
    }

    #[test]
    fn a_line_longer_than_the_limit_is_refused() {
        let err = read_line_capped(&mut Cursor::new(b"0123456789\n".to_vec()), 5).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let line = read_line_capped(&mut Cursor::new(b"0123456789\n".to_vec()), 20).unwrap();
        assert_eq!(line.as_deref(), Some(&b"0123456789\n"[..]));
        assert_eq!(
            read_line_capped(&mut Cursor::new(Vec::new()), 5).unwrap(),
            None
        );
    }

    #[test]
    fn messages_survive_a_round_trip_with_pixels() {
        let mut out = Vec::new();
        write_message(&mut out, &request("a.png"), &[]).unwrap();
        let pixels = Reply::Pixels {
            width: 2,
            height: 1,
        };
        write_message(&mut out, &pixels, &[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();

        let mut input = Cursor::new(out);
        let (got, payload) = read_message::<Request>(&mut input).unwrap().unwrap();
        assert_eq!(got, request("a.png"));
        assert!(payload.is_empty());
        let (got, payload) = read_message::<Reply>(&mut input).unwrap().unwrap();
        assert_eq!(got, pixels);
        assert_eq!(payload, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(read_message::<Reply>(&mut input).unwrap().is_none());
    }

    #[test]
    fn a_path_with_non_ascii_letters_round_trips() {
        let mut out = Vec::new();
        write_message(&mut out, &request("café/图.png"), &[]).unwrap();
        let (got, _) = read_message::<Request>(&mut Cursor::new(out))
            .unwrap()
            .unwrap();
        assert_eq!(got, request("café/图.png"));
    }

    #[test]
    fn an_oversized_payload_is_refused() {
        let input = b"{\"msg\":{\"Failed\":\"x\"},\"bytes\":999999999999}\n".to_vec();
        let err = read_message::<Reply>(&mut Cursor::new(input)).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }
}
