//! The real `blaze --preview-helper` process, spoken to over its stdin and stdout.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn helper() -> Child {
    Command::new(env!("CARGO_BIN_EXE_blaze"))
        .arg("--preview-helper")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the helper")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("blaze-helper-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Wait up to `limit` for the process to end.
fn ends_within(child: &mut Child, limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if child.try_wait().unwrap().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn a_real_helper_draws_a_png() {
    let dir = temp_dir("png");
    let path = dir.join("a.png");
    image::RgbaImage::from_pixel(8, 4, image::Rgba([255, 0, 0, 255]))
        .save_with_format(&path, image::ImageFormat::Png)
        .unwrap();

    let mut child = helper();
    let mut stdin = child.stdin.take().unwrap();
    let request = serde_json::json!({
        "msg": {
            "path": path,
            "version": 1,
            "kind": "Image",
            "job": { "Draw": { "long_side": 512 } }
        },
        "bytes": 0
    });
    writeln!(stdin, "{request}").unwrap();
    stdin.flush().unwrap();

    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let reply: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(
        reply["msg"],
        serde_json::json!({ "Pixels": { "width": 8, "height": 4 } })
    );
    assert_eq!(reply["bytes"], 8 * 4 * 4);
    let mut pixels = vec![0; 8 * 4 * 4];
    out.read_exact(&mut pixels).unwrap();
    assert_eq!(pixels[..4], [255, 0, 0, 255]);

    drop(stdin);
    assert!(ends_within(&mut child, Duration::from_secs(5)));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_helper_exits_when_its_input_closes() {
    let mut child = helper();
    drop(child.stdin.take());
    assert!(ends_within(&mut child, Duration::from_secs(5)));
    assert!(child.wait().unwrap().success());
}
