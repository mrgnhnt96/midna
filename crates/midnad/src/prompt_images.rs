//! `session.prompt_images`: a small picture of the image sent with a prompt, for the app's
//! prompt list (⌘P).
//!
//! Both agents keep the images in the conversation's transcript (JSONL), so nothing is saved
//! here and prompts from before this existed have pictures too. Claude Code (2.1.319) writes a
//! prompt as a `user` entry, or as a `queued_command` attachment when it was sent while Claude
//! worked, each with a text block and base64 `image` blocks. Codex writes a `user` message whose
//! `input_image` blocks hold data URLs, wrapped in `<image name=…>` … `</image>` texts.
//!
//! An entry is matched to a prompt by its text, and by time when several say the same.
use crate::daemon::Daemon;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use image::{DynamicImage, GenericImageView, ImageFormat, ImageReader, Limits};
use midna_proto::prompts::{self as scr, NoteMark};
use midna_proto::*;
use serde_json::Value;
use std::io::{BufRead, BufReader, Cursor};
use std::path::{Path, PathBuf};

/// Most prompts asked for at once.
pub const MAX_ASKED: usize = 64;
/// The picture's size: twice the 96×60 points it's shown at.
const W: u32 = 192;
const H: u32 = 120;
/// The widest part of an image shown around a note, in its pixels.
const WIDEST: f32 = 800.;
/// An entry this far (seconds) from a prompt that has no words isn't it.
const NEAR: i64 = 120;

/// A prompt's images in a transcript, still base64.
struct Entry {
    text: String,
    at: i64,
    images: Vec<String>,
}

/// The pictures of prompts `ns` in terminal `sid` that have an image.
pub fn get(d: &Daemon, sid: &str, ns: &[u32]) -> Vec<PromptImage> {
    let Some(transcript) = d.core().state.session(sid).and_then(|s| s.agent_info.as_ref()?.transcript_path.clone()) else { return vec![] };
    let wanted: Vec<PromptMark> = crate::prompts::list(d, sid).into_iter().filter(|m| ns.contains(&m.n) && scr::strip_images(&m.text).1 > 0).collect();
    let mut files: Vec<(PathBuf, Vec<PromptMark>)> = vec![];
    for m in wanted {
        let Some(path) = transcript_of(Path::new(&transcript), &m) else { continue };
        match files.iter_mut().find(|(p, _)| *p == path) {
            Some((_, l)) => l.push(m),
            None => files.push((path, vec![m])),
        }
    }
    files.iter().flat_map(|(path, marks)| from_file(path, marks)).collect()
}

/// The transcript a prompt is in: the one the agent writes now, or for a prompt before a /clear,
/// that conversation's file beside it (Claude names each after its session id).
fn transcript_of(now: &Path, m: &PromptMark) -> Option<PathBuf> {
    if m.on_screen {
        return Some(now.to_path_buf());
    }
    let conv = m.conversation.as_deref().filter(|c| !c.is_empty() && c.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))?;
    Some(now.with_file_name(format!("{conv}.jsonl"))).filter(|p| p.is_file())
}

/// The pictures of `marks` from one transcript. Only the entry nearest each prompt is decoded.
fn from_file(path: &Path, marks: &[PromptMark]) -> Vec<PromptImage> {
    let Ok(file) = std::fs::File::open(path) else { return vec![] };
    let asked: Vec<(String, i64)> = marks.iter().map(|m| (norm(&m.text), time::parse_rfc3339(&m.at).unwrap_or(0))).collect();
    let mut best: Vec<Option<(i64, Entry)>> = marks.iter().map(|_| None).collect();
    let mut r = BufReader::with_capacity(1 << 16, file);
    let mut line = vec![];
    loop {
        line.clear();
        match r.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let Some(e) = std::str::from_utf8(&line).ok().and_then(entry) else { continue };
        let text = norm(&e.text);
        let near = asked.iter().enumerate().filter(|(_, (t, _))| *t == text).map(|(i, (_, at))| (at.abs_diff(e.at) as i64, i)).min();
        if let Some((off, i)) = near
            && (!text.is_empty() || off <= NEAR)
            && best[i].as_ref().is_none_or(|(b, _)| off < *b)
        {
            best[i] = Some((off, e));
        }
    }
    marks.iter().zip(best).filter_map(|(m, b)| picture(m, &b?.1.images)).collect()
}

/// A prompt's text to compare by: the two sides number and place the image chips differently.
fn norm(text: &str) -> String {
    scr::strip_images(text).0.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A transcript line that is a prompt with images. Tool results hold images too, and are most
/// of a long transcript, so a line is parsed only when it can be one.
fn entry(line: &str) -> Option<Entry> {
    let claude = line.contains("\"human\"") && line.contains("\"image\"");
    if !claude && !line.contains("\"input_image\"") {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    let blocks = match v["type"].as_str()? {
        "user" if v["origin"]["kind"] == "human" && v["isMeta"] != true && v["isSidechain"] != true => &v["message"]["content"],
        "attachment" if v["attachment"]["type"] == "queued_command" && v["attachment"]["origin"]["kind"] == "human" => &v["attachment"]["prompt"],
        "response_item" if v["payload"]["role"] == "user" => &v["payload"]["content"],
        _ => return None,
    }
    .as_array()?;
    let mut e = Entry { text: String::new(), at: v["timestamp"].as_str().and_then(time::parse_rfc3339).unwrap_or(0), images: vec![] };
    for b in blocks {
        match b["type"].as_str() {
            Some("text" | "input_text") => {
                let t = b["text"].as_str().unwrap_or("");
                if !t.starts_with("<image name=") && t != "</image>" {
                    e.text.push_str(t);
                    e.text.push('\n');
                }
            }
            Some("image") => e.images.extend(b["source"]["data"].as_str().map(str::to_string)),
            Some("input_image") => e.images.extend(b["image_url"].as_str().and_then(|u| u.split_once(";base64,")).map(|(_, d)| d.to_string())),
            _ => {}
        }
    }
    (!e.images.is_empty()).then_some(e)
}

/// The picture for a prompt: its first note's image around that note, else its first image.
fn picture(m: &PromptMark, images: &[String]) -> Option<PromptImage> {
    let note = scr::parts(&m.text).notes.into_iter().find_map(|n| Some((n.image?, n.mark?))).filter(|(i, _)| *i < images.len());
    let bytes = B64.decode(images.get(note.map_or(0, |n| n.0))?).ok()?;
    let mut r = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(20_000);
    limits.max_image_height = Some(20_000);
    r.limits(limits);
    let (img, mark) = crop(&r.decode().ok()?, note.map(|n| n.1));
    let mut png = vec![];
    img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).ok()?;
    Some(PromptImage { n: m.n, data: B64.encode(png), mark })
}

/// The 8 by 5 part of `img` around `mark`, and where the mark is in it. Half the image's width
/// (a screenshot's text and shapes stay recognizable), or enough for a bigger area; with no
/// mark, as much of the image as fits, from its top.
fn crop(img: &DynamicImage, mark: Option<NoteMark>) -> (DynamicImage, Vec<f32>) {
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let ratio = W as f32 / H as f32;
    let (x0, y0, x1, y1) = match mark {
        Some(NoteMark::Pin { x, y }) => (x, y, x, y),
        Some(NoteMark::Area { x0, y0, x1, y1 }) => (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)),
        None => (0.5, 0., 0.5, 0.),
    };
    let (x0, y0, x1, y1) = (x0 * iw, y0 * ih, x1 * iw, y1 * ih);
    let want = match mark {
        Some(_) => (iw / 2.).min(WIDEST).max(W as f32).max((x1 - x0) * 1.25).max((y1 - y0) * 1.25 * ratio),
        None => iw,
    };
    let w = want.min(iw).min(ih * ratio).max(1.);
    let h = (w / ratio).min(ih).max(1.);
    let left = ((x0 + x1 - w) / 2.).clamp(0., iw - w);
    let top = ((y0 + y1 - h) / 2.).clamp(0., ih - h);
    let part = img.crop_imm(left as u32, top as u32, (w.round() as u32).max(1), (h.round() as u32).max(1));
    let at = |x: f32, y: f32| [((x - left) / w).clamp(0., 1.), ((y - top) / h).clamp(0., 1.)];
    let mark = match mark {
        Some(NoteMark::Pin { .. }) => at(x0, y0).to_vec(),
        Some(NoteMark::Area { .. }) => [at(x0, y0), at(x1, y1)].concat(),
        None => vec![],
    };
    (part.resize_exact(W, H, image::imageops::FilterType::Triangle), mark)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HEAD: &str = "Annotations (coordinates are percentages from the image's top-left):";

    /// Left half red, right half blue.
    fn png(w: u32, h: u32) -> String {
        let img = image::RgbImage::from_fn(w, h, |x, _| image::Rgb(if x < w / 2 { [255, 0, 0] } else { [0, 0, 255] }));
        let mut out = vec![];
        img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
        B64.encode(out)
    }

    fn mark(n: u32, text: &str, at: &str) -> PromptMark {
        PromptMark { n, text: text.into(), at: at.into(), on_screen: true, ..Default::default() }
    }

    fn colour(p: &PromptImage) -> [u8; 3] {
        let img = image::load_from_memory(&B64.decode(&p.data).unwrap()).unwrap().to_rgb8();
        assert_eq!(img.dimensions(), (W, H));
        img.get_pixel(W / 2, H / 2).0
    }

    #[test]
    fn pictures_come_from_typed_queued_and_codex_prompts() {
        let dir = std::env::temp_dir().join(format!("midna-prompt-images-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.jsonl");
        let image = json!({ "type": "image", "source": { "type": "base64", "data": png(1000, 600) } });
        let text = |x: u32| format!("[Image #1]\n{HEAD}\n1. [x={x}, y=50] Look");
        let lines = [
            json!({ "type": "user", "origin": { "kind": "human" }, "timestamp": "2026-12-30T02:00:00Z", "message": { "content": [{ "type": "text", "text": text(10) }, image] } }),
            json!({ "type": "attachment", "timestamp": "2026-12-30T02:01:00Z", "attachment": { "type": "queued_command", "origin": { "kind": "human" }, "prompt": [{ "type": "text", "text": text(90) }, image] } }),
            // A tool's screenshot, and Claude's own note about the image.
            json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "content": [image] }] } }),
            json!({ "type": "user", "isMeta": true, "origin": { "kind": "human" }, "message": { "content": [{ "type": "text", "text": "[Image: source: /x.png]" }, image] } }),
            json!({ "type": "response_item", "timestamp": "2026-12-30T02:02:00Z", "payload": { "role": "user", "content": [
                { "type": "input_text", "text": "<image name=[Image #1] path=\"/x.png\">" }, { "type": "input_image", "image_url": format!("data:image/png;base64,{}", png(50, 900)) },
                { "type": "input_text", "text": "</image>" }, { "type": "input_text", "text": "from codex [Image #1]" }] } }),
        ];
        std::fs::write(&path, lines.iter().map(|l| l.to_string()).collect::<Vec<_>>().join("\n")).unwrap();
        let marks = [
            mark(1, &text(10), "2026-12-30T02:00:00Z"),
            mark(2, &text(90), "2026-12-30T02:01:00Z"),
            mark(3, "[Image #1] from codex", "2026-12-30T02:02:00Z"),
            mark(4, "[Image #9] not in there", "2026-12-30T02:03:00Z"),
            mark(5, "[Image #9]", "2026-12-30T09:00:00Z"),
        ];
        let got = from_file(&path, &marks);
        assert_eq!(got.iter().map(|p| p.n).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!((colour(&got[0]), colour(&got[1])), ([255, 0, 0], [0, 0, 255]), "each around its own pin");
        assert!((got[0].mark[0] - 0.2).abs() < 0.01 && (got[1].mark[0] - 0.8).abs() < 0.01, "{:?} {:?}", got[0].mark, got[1].mark);
        assert!(got[2].mark.is_empty(), "no note on it");
        assert!(from_file(&dir.join("gone.jsonl"), &marks).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_same_words_go_by_time() {
        let dir = std::env::temp_dir().join(format!("midna-prompt-images-same-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.jsonl");
        let line = |at: &str, w: u32| {
            json!({ "type": "user", "origin": { "kind": "human" }, "timestamp": at, "message": { "content": [{ "type": "text", "text": "[Image #1]" }, { "type": "image", "source": { "data": png(w, 100) } }] } }).to_string()
        };
        std::fs::write(&path, [line("2026-12-30T02:00:00Z", 160), line("2026-12-30T03:00:00Z", 100)].join("\n")).unwrap();
        let got = from_file(&path, &[mark(1, "[Image #1]", "2026-12-30T02:00:01Z"), mark(2, "[Image #2]", "2026-12-30T03:00:01Z")]);
        assert_eq!(got.iter().map(|p| p.n).collect::<Vec<_>>(), [1, 2]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_crop_holds_the_whole_area() {
        let img = DynamicImage::new_rgb8(2000, 1000);
        let (_, m) = crop(&img, Some(NoteMark::Area { x0: 0.1, y0: 0.1, x1: 0.7, y1: 0.5 }));
        assert!(m[0] > 0.05 && m[2] < 0.95 && m[1] >= 0. && m[3] < 1., "{m:?}");
        // An odd shape: a tall page, and a one-pixel strip.
        for (w, h) in [(300, 9000), (1, 1), (1700, 3)] {
            let (p, _) = crop(&DynamicImage::new_rgb8(w, h), Some(NoteMark::Pin { x: 1., y: 1. }));
            assert_eq!(p.dimensions(), (W, H));
        }
    }

    #[test]
    fn before_a_clear_is_that_conversations_file() {
        let now = Path::new("/nonexistent/now.jsonl");
        assert_eq!(transcript_of(now, &mark(1, "a", "")).as_deref(), Some(now));
        let old = |c: &str| PromptMark { on_screen: false, conversation: Some(c.into()), ..mark(1, "a", "") };
        assert_eq!(transcript_of(now, &old("../secret")), None);
        assert_eq!(transcript_of(now, &old("gone")), None);
    }
}
