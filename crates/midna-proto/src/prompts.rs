//! The human's prompts on an agent's screen (prompt fast travel). Shared by midnad, which
//! scrolls the agent to a prompt (`session.jump_prompt`), and the app, which reads each frame
//! to show where the view is.
//!
//! Claude Code and Codex draw full-screen (alternate screen), so their conversation never
//! reaches the terminal's scrollback: the agent scrolls it, and only the visible screen can be
//! read. What Claude Code (2.1.289) draws there:
//! - each prompt in the transcript as a row starting `❯ ` (the first line of it; continuation
//!   rows are indented). Slash commands look the same but fire no `UserPromptSubmit`;
//! - while scrolled back, the prompt the top of the view belongs to pinned on row 0, and a hint
//!   drawn over the right of the last transcript row: `Jump to bottom: fn+↓ to scroll`
//!   (2.1.291: `Jump to bottom (click) ↓`), or `3 new messages (click) ↓` once output arrives
//!   below the view;
//! - the input box below the transcript, between two `─` rules, its first row also `❯ `.
//!
//! Codex marks prompts with `› `.

/// Characters that start a prompt row: Claude Code's and Codex's.
pub const MARKERS: [char; 2] = ['❯', '›'];

/// Where Claude Code's scrolled-back hint starts in a row, if the row has one: `Jump to
/// bottom…`, or `N new message(s) (click) ↓` / `N new message(s): fn+↓ to scroll` (a count must
/// lead it and the rest of the hint follow, so prose saying "new message" doesn't count).
/// Claude draws the hint over whatever the row holds, so it can start mid-row, with one space
/// before it and text after it.
fn scrolled_hint(line: &str) -> Option<usize> {
    if let Some(at) = line.find("Jump to bottom") {
        return Some(at);
    }
    line.match_indices(" new message").find_map(|(at, m)| {
        let tail = &line[at + m.len()..];
        let tail = tail.strip_prefix('s').unwrap_or(tail);
        if !tail.starts_with(" (click) ↓") && !(tail.starts_with(": ") && tail.contains("↓ to scroll")) {
            return None;
        }
        let head = &line[..at];
        let start = head.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        (start < at && (start == 0 || head[..start].ends_with(' '))).then_some(start)
    })
}

/// What one screen shows of the prompts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenScan {
    /// Prompt rows above the input box, top to bottom: (row, text after the marker).
    pub rows: Vec<(u16, String)>,
    /// The agent says its view is scrolled back.
    pub scrolled: bool,
}

/// Where the top of the view is in the conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Here {
    /// No known prompt on screen (in the middle of a long reply).
    Unknown,
    /// Above the first prompt (the agent's banner).
    BeforeFirst,
    /// In this prompt or its reply (an index into the prompt list).
    At(usize),
}

/// A prompt's text as the screen shows its first row: first line, whitespace collapsed.
pub fn key(prompt: &str) -> String {
    let first = prompt.trim_start().lines().next().unwrap_or("");
    first.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Does a prompt row's text (`row`, after the marker) show this prompt? The row may be cut
/// short by the screen width or by the agent's own overlay, so a long enough prefix counts.
pub fn matches(row: &str, prompt: &str) -> bool {
    let (a, b) = (key(row), key(prompt));
    let a = a.trim_end_matches('…').trim_end();
    // Claude shows a prompt of several lines on one row, its lines joined.
    let all = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    !a.is_empty() && (a == b || a == all || (a.chars().count() >= 8 && (b.starts_with(a) || all.starts_with(a))))
}

// ------------------------------------------------------------------ what a prompt says

/// Where a note is marked on its image, in fractions of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoteMark {
    Pin { x: f32, y: f32 },
    Area { x0: f32, y0: f32, x1: f32, y1: f32 },
}

/// A numbered note on one of the prompt's images, or on an audio clip.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PromptNote {
    /// The image it's on: 0 for the first one attached. None for a clip's note.
    pub image: Option<usize>,
    pub mark: Option<NoteMark>,
    pub text: String,
}

/// A prompt taken apart: what the human typed and the notes they pinned, without the attach
/// sheet's wording around them (midna-app `annotate::notes_text`, `clip::clip_text`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PromptParts {
    /// The typed words, whitespace collapsed, without the agent's `[Image #N]` chips.
    pub words: String,
    pub notes: Vec<PromptNote>,
    /// How many images it has (its `[Image #N]` chips).
    pub images: usize,
    /// The names of its audio clips.
    pub clips: Vec<String>,
}

/// `text` without its `[Image #N]` chips (and the brackets around one, "([Image #34])"), and
/// how many there were.
pub fn strip_images(text: &str) -> (String, usize) {
    const OPEN: &str = "[Image #";
    let (mut out, mut rest, mut n) = (String::new(), text, 0);
    while let Some(at) = rest.find(OPEN) {
        let tail = &rest[at + OPEN.len()..];
        let digits = tail.len() - tail.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let Some(after) = tail[digits..].strip_prefix(']').filter(|_| digits > 0) else {
            out.push_str(&rest[..at + OPEN.len()]);
            rest = tail;
            continue;
        };
        n += 1;
        out.push_str(&rest[..at]);
        rest = after;
        if out.ends_with('(') && let Some(r) = rest.strip_prefix(')') {
            out.pop();
            rest = r;
        }
        out.push(' ');
    }
    out.push_str(rest);
    (out, n)
}

/// `"2. [x=16-42, y=17] Look"` as (2, its mark, "Look"). A clip's mark is a time, so it has none.
fn note_line(line: &str) -> Option<(usize, Option<NoteMark>, &str)> {
    let (n, rest) = line.split_once(". [")?;
    let n = n.parse().ok()?;
    let (mark, text) = rest.split_once(']')?;
    if !mark.chars().all(|c| c.is_ascii_digit() || "xy=, -:.".contains(c)) {
        return None;
    }
    let pct = |s: &str| s.parse::<f32>().ok().map(|v| (v / 100.).clamp(0., 1.));
    let span = |s: &str| match s.split_once('-') {
        Some((a, b)) => Some((pct(a)?, pct(b)?)),
        None => pct(s).map(|v| (v, v)),
    };
    let at = mark.strip_prefix("x=").and_then(|m| m.split_once(", y=")).and_then(|(x, y)| {
        let ((x0, x1), (y0, y1)) = (span(x)?, span(y)?);
        Some(if x.contains('-') || y.contains('-') { NoteMark::Area { x0, y0, x1, y1 } } else { NoteMark::Pin { x: x0, y: y0 } })
    });
    Some((n, at, text.trim()))
}

/// Take a prompt apart (see [`PromptParts`]).
pub fn parts(prompt: &str) -> PromptParts {
    #[derive(PartialEq)]
    enum In {
        Words,
        /// Under "Annotations (…):": the image its notes are on, and the last note's number.
        Notes(usize, usize),
        /// Under "Audio: …": its path, then its notes and transcript.
        Clip(usize),
        Transcript,
    }
    let (text, images) = strip_images(prompt);
    let mut out = PromptParts { images, ..Default::default() };
    let mut words: Vec<&str> = vec![];
    let mut at = In::Words;
    let mut gap = false; // a blank line since the last note
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            gap = true;
            continue;
        }
        let after_gap = std::mem::take(&mut gap);
        if line.starts_with("Annotations (coordinates are percentages from ") {
            at = In::Notes(0, 0);
            continue;
        }
        if line == "———" {
            at = In::Words;
            continue;
        }
        if let Some(name) = line.strip_prefix("Audio: ").filter(|_| at == In::Words) {
            // Only the sheet's own block: its next line is the clip's path.
            if text.lines().map(str::trim).skip_while(|l| *l != line).nth(1).is_some_and(crate::paths::is_absolute) {
                out.clips.push(name.to_string());
                at = In::Clip(0);
                continue;
            }
        }
        match &mut at {
            In::Words => words.push(line),
            In::Notes(image, last) => {
                if let Some((n, _)) = line.strip_prefix("Image ").filter(|l| l.ends_with("):")).and_then(|l| l.split_once(" (")) && let Ok(n) = n.parse::<usize>() {
                    (*image, *last) = (n.saturating_sub(1), 0);
                } else if let Some((n, mark, text)) = note_line(line).filter(|(n, ..)| *n == *last + 1) {
                    *last = n;
                    out.notes.push(PromptNote { image: Some(*image), mark, text: text.into() });
                } else if let Some(note) = out.notes.last_mut().filter(|_| !after_gap && *last > 0) {
                    // A note of several lines.
                    note.text = format!("{} {line}", note.text).trim().to_string();
                } else {
                    at = In::Words;
                    words.push(line);
                }
            }
            In::Clip(last) => {
                if line == "Transcript:" {
                    at = In::Transcript;
                } else if let Some((n, _, text)) = note_line(line).filter(|(n, ..)| *n == *last + 1) {
                    *last = n;
                    if text != "(marked, no note)" {
                        out.notes.push(PromptNote { text: text.into(), ..Default::default() });
                    }
                } else if let Some(note) = out.notes.last_mut().filter(|_| !after_gap && *last > 0) {
                    note.text = format!("{} {line}", note.text).trim().to_string();
                }
            }
            In::Transcript => {}
        }
    }
    out.words = words.iter().flat_map(|l| l.split_whitespace()).collect::<Vec<_>>().join(" ");
    out
}

/// What a prompt says, on one line, for lists that name prompts: the typed words, then its
/// notes. One with neither is named by what's attached ("2 images").
pub fn title(prompt: &str) -> String {
    let p = parts(prompt);
    let said: Vec<&str> = std::iter::once(p.words.as_str()).chain(p.notes.iter().map(|n| n.text.as_str())).filter(|s| !s.is_empty()).collect();
    if !said.is_empty() {
        return said.join(" · ").split_whitespace().collect::<Vec<_>>().join(" ");
    }
    match p.images {
        0 if p.clips.is_empty() => key(prompt),
        0 => p.clips.join(", "),
        1 => "Image".into(),
        n => format!("{n} images"),
    }
}

fn is_rule(line: &str) -> bool {
    let t = line.trim();
    let n = t.chars().count();
    n >= 10 && t.chars().filter(|&c| c == '─').count() * 10 >= n * 8
}

/// Read the prompt rows off a screen (`lines`, one per row). `cursor_row` is the cursor's row
/// (inside the input box), which bounds the transcript like the input box's top rule does.
pub fn scan(lines: &[String], cursor_row: Option<u16>) -> ScreenScan {
    let rules: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| is_rule(l)).map(|(i, _)| i).collect();
    let mut end = lines.len();
    if rules.len() >= 2 {
        end = rules[rules.len() - 2];
    }
    if let Some(c) = cursor_row {
        end = end.min(c as usize);
    }
    let mut out = ScreenScan::default();
    for (i, line) in lines.iter().enumerate().take(end) {
        let mut text = line.as_str();
        if let Some(at) = scrolled_hint(text) {
            out.scrolled = true;
            text = &text[..at];
        }
        let mut chars = text.chars();
        if chars.next().is_some_and(|c| MARKERS.contains(&c)) {
            let rest = chars.as_str();
            if rest.is_empty() || rest.starts_with(' ') {
                out.rows.push((i as u16, rest.trim().to_string()));
            }
        }
    }
    out
}

/// Which prompt each scanned row shows: an index into `prompts` (oldest first), or None for a
/// row that is no known prompt (a slash command). Rows go down the screen in conversation
/// order, each to the next match after the one above it. A repeated prompt text starts from the
/// occurrence that places the most rows, then the one nearest `hint` (the newest when None).
pub fn assign(rows: &[(u16, String)], prompts: &[String], hint: Option<usize>) -> Vec<Option<usize>> {
    let shows = |row: usize, i: usize| matches(&rows[row].1, &prompts[i]);
    let Some(lead) = (0..rows.len()).find(|&r| (0..prompts.len()).any(|i| shows(r, i))) else {
        return vec![None; rows.len()];
    };
    let from = |start: usize| {
        let mut out = vec![None; rows.len()];
        out[lead] = Some(start);
        let mut last = start;
        for (r, slot) in out.iter_mut().enumerate().skip(lead + 1) {
            *slot = (last + 1..prompts.len()).find(|&i| shows(r, i));
            last = slot.unwrap_or(last);
        }
        out
    };
    let hint = hint.unwrap_or(prompts.len());
    let placed = |a: &[Option<usize>]| a.iter().flatten().count();
    (0..prompts.len()).filter(|&i| shows(lead, i)).map(|i| (i, from(i))).min_by_key(|(i, a)| (std::cmp::Reverse(placed(a)), i.abs_diff(hint))).map(|(_, a)| a).unwrap_or_default()
}

/// Where the top of the view is, from the assigned rows: a prompt on the top two rows (row 0
/// is the one Claude Code pins while scrolled back) is the one being read; else the reply at
/// the top belongs to the prompt before the first one visible.
pub fn here(rows: &[(u16, String)], assigned: &[Option<usize>]) -> Here {
    let known: Vec<(u16, usize)> = rows.iter().zip(assigned).filter_map(|((r, _), a)| a.map(|a| (*r, a))).collect();
    if let Some(&(_, i)) = known.iter().rev().find(|(r, _)| *r <= 1) {
        return Here::At(i);
    }
    match known.first() {
        Some(&(_, 0)) => Here::BeforeFirst,
        Some(&(_, i)) => Here::At(i - 1),
        None => Here::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(s: &str) -> Vec<String> {
        s.lines().map(str::to_string).collect()
    }

    fn prompts() -> Vec<String> {
        ["alpha: list the numbers 1 to 30, one per line, no tools", "bravo: list 30 fruits one per line, no tools", "charlie: list 30 countries one per line, no tools"]
            .map(String::from)
            .to_vec()
    }

    const RULE: &str = "────────────────────────────────────────────────────────────";

    #[test]
    fn a_prompt_is_named_by_its_words_and_notes() {
        let one = "[Image #38]\nAnnotations (coordinates are percentages from the image's top-left):\n1. [x=22, y=54] We don't have assembly instructions";
        assert_eq!(title(one), "We don't have assembly instructions");
        let p = parts(one);
        assert_eq!((p.images, p.words.as_str()), (1, ""));
        assert_eq!(p.notes[0].mark, Some(NoteMark::Pin { x: 0.22, y: 0.54 }));

        let typed = "Apply this to all[Image #16]\nAnnotations (coordinates are percentages from the image's top-left):\n1. [x=16-20, y=17-42] Display the length\nand width";
        assert_eq!(title(typed), "Apply this to all · Display the length and width");
        assert_eq!(parts(typed).notes[0].mark, Some(NoteMark::Area { x0: 0.16, y0: 0.17, x1: 0.2, y1: 0.42 }));

        assert_eq!(title("Do the same here ([Image #34])"), "Do the same here");
        assert_eq!(title("fix  the tests\nand more"), "fix the tests and more");
        assert_eq!((title("[Image #1]"), title("[Image #1] [Image #2]")), ("Image".into(), "2 images".into()));
        assert_eq!(title("[Image #x] stays"), "[Image #x] stays");
        assert_eq!(title(""), "");
    }

    #[test]
    fn notes_know_which_image_they_are_on() {
        let p = parts(
            "[Image #1] [Image #2]\n\nAnnotations (coordinates are percentages from each image's top-left; images are in the order attached):\n\nImage 2 (pasted image):\n1. [x=14-15, y=31-35] First\n2. [x=1, y=2] Second\n\nAnd this was typed after",
        );
        assert_eq!(p.images, 2);
        assert_eq!(p.notes.iter().map(|n| (n.image, n.text.as_str())).collect::<Vec<_>>(), [(Some(1), "First"), (Some(1), "Second")]);
        assert_eq!(p.words, "And this was typed after");
    }

    #[test]
    fn a_clip_is_named_by_its_notes_or_its_file() {
        let clip = "Audio: bug.m4a\n/tmp/bug.m4a\n\nNotes (times are minutes:seconds into the clip):\n1. [0:09.3] Here\n2. [0:19.0-0:27.0] (marked, no note)\n\nTranscript:\n[0:00] Okay so";
        assert_eq!(title(clip), "Here");
        assert_eq!(title("Audio: bug.m4a\n/tmp/bug.m4a"), "bug.m4a");
        assert_eq!(title("Audio: is it on?\nI can't hear it"), "Audio: is it on? I can't hear it", "typed words that only look like a clip");
    }

    #[test]
    fn keys_and_matching() {
        assert_eq!(key("  fix   the\ttests\nand more"), "fix the tests");
        assert!(matches("fix the tests", "fix the tests\nplease"));
        // cut short by the width or by Claude's "Jump to bottom" hint
        assert!(matches("charlie: list 30 countries one p", "charlie: list 30 countries one per line"));
        assert!(!matches("ship", "ship it"), "too short a prefix to trust");
        assert!(matches("ship it", "ship it"));
        assert!(!matches("ship it now", "ship it"));
        assert!(!matches("", "x"));
        assert!(matches("[Image #5] Annotations (coordinates are perc…", "[Image #5]\nAnnotations (coordinates are percentages)"), "lines joined on one row");
    }

    #[test]
    fn scrolled_back_claude_screen() {
        // Claude Code 2.1.289 after one PageUp: bravo pinned on row 0, charlie's prompt below.
        let s = screen(&format!(
            "❯ bravo: list 30 fruits one per line, no tools\n  23. Grapefruit\n\n✻ Cooked for 5s\n\n❯ charlie: list 30 countries one per line, no tools\n\n⏺ 1. Afghanistan\n  10. Chile                        Jump to bottom: fn+↓ to scroll\n\n{RULE}\n❯ \n{RULE}\n  Haiku 4.5 · $0.04"
        ));
        let sc = scan(&s, Some(11));
        assert!(sc.scrolled);
        assert_eq!(sc.rows.iter().map(|r| r.0).collect::<Vec<_>>(), [0, 5], "the input box's ❯ is not a prompt");
        let a = assign(&sc.rows, &prompts(), None);
        assert_eq!(a, [Some(1), Some(2)]);
        assert_eq!(here(&sc.rows, &a), Here::At(1));
    }

    #[test]
    fn hint_cut_prompt_and_live_screen() {
        let s = screen(&format!("  29. Fig\n\n❯ charlie: list 30 countries one p Jump to bottom: fn+↓ to scroll\n\n{RULE}\n❯ typing\n{RULE}"));
        let sc = scan(&s, Some(5));
        assert!(sc.scrolled);
        let a = assign(&sc.rows, &prompts(), None);
        assert_eq!(a, [Some(2)]);
        assert_eq!(here(&sc.rows, &a), Here::At(1), "the reply above charlie's prompt is bravo's");

        let live = screen(&format!("  30. Norway\n\n{RULE}\n❯\n{RULE}"));
        let sc = scan(&live, Some(3));
        assert!(!sc.scrolled);
        assert!(sc.rows.is_empty());
        assert_eq!(here(&sc.rows, &[]), Here::Unknown);
    }

    #[test]
    fn new_messages_hint_means_scrolled() {
        // Claude Code 2.1.291, scrolled back while it works: the hint counts the new output.
        let s = screen(&format!(
            "❯ alpha: list the numbers 1 to 30, one per line, no tools\n❯ bravo: list 30 fruits one per line, no tools\n\n⏺ Apple\n  Coconut                                       1 new message (click) ↓\n\n{RULE}\n❯\n{RULE}"
        ));
        let sc = scan(&s, Some(7));
        assert!(sc.scrolled);
        assert_eq!(here(&sc.rows, &assign(&sc.rows, &prompts(), None)), Here::At(1));
        let s = screen(&format!("  20                                  Jump to bottom (click) ↓\n\n{RULE}\n❯\n{RULE}"));
        assert!(scan(&s, Some(3)).scrolled);
        // a prompt row cut by the hint
        let s = screen(&format!("❯ charlie: list 30 countries  12 new messages (click) ↓\n{RULE}\n❯\n{RULE}"));
        assert_eq!(scan(&s, Some(2)).rows, [(0, "charlie: list 30 countries".to_string())]);
        // prose about new messages is not the hint
        let s = screen(&format!("⏺ The 1 new message ↓ hint, and 3 new messages here\n{RULE}\n❯\n{RULE}"));
        assert!(!scan(&s, Some(2)).scrolled);
        let s = screen(&format!("⏺ The hint reads x2 new messages (click) ↓\n{RULE}\n❯\n{RULE}"));
        assert!(!scan(&s, Some(2)).scrolled, "the count must stand alone");
        // drawn over the middle of a list item, one space before it and text after it
        let s = screen(&format!(
            "  3. Results page: I'll update the G8 page with this install guide and the new res 2 new messages (click) ↓ done.\n{RULE}\n❯\n{RULE}"
        ));
        assert!(scan(&s, Some(2)).scrolled);
        let s = screen(&format!("2 new messages (click) ↓\n{RULE}\n❯\n{RULE}"));
        assert!(scan(&s, Some(2)).scrolled);
        // Claude Code 2.1.307 in Midna Dev: no (click)
        let s = screen(&format!("  line 4                                 1 new message: fn+↓ to scroll\n{RULE}\n❯\n{RULE}"));
        assert!(scan(&s, Some(2)).scrolled);
    }

    #[test]
    fn top_of_history_and_slash_commands() {
        let s = screen(&format!(
            " ▐▛███▛█   Claude Code v2.1.289\n\n❯ /model haiku\n  ⎿  Set model\n\n❯ alpha: list the numbers 1 to 30, one per line, no tools\n\n⏺ 1\n{RULE}\n❯\n{RULE}"
        ));
        let sc = scan(&s, None);
        let a = assign(&sc.rows, &prompts(), None);
        assert_eq!(a, [None, Some(0)]);
        assert_eq!(here(&sc.rows, &a), Here::BeforeFirst);
    }

    #[test]
    fn repeated_prompts_follow_the_hint_then_order() {
        let ps: Vec<String> = ["ship it", "fix the build", "ship it", "fix the build"].map(String::from).to_vec();
        let rows = vec![(3, "ship it".to_string()), (9, "fix the build".to_string())];
        assert_eq!(assign(&rows, &ps, None), [Some(2), Some(3)], "newest by default");
        assert_eq!(assign(&rows, &ps, Some(0)), [Some(0), Some(1)]);
    }

    #[test]
    fn repeated_prompts_start_where_every_row_fits() {
        let ps: Vec<String> = ["[Image #1]\nLeft", "[Image #1]\nRight", "close it"].map(String::from).to_vec();
        let rows = vec![(2, "[Image #1]".to_string()), (4, "[Image #1]".to_string()), (6, "close it".to_string())];
        for hint in [None, Some(0), Some(1), Some(2)] {
            assert_eq!(assign(&rows, &ps, hint), [Some(0), Some(1), Some(2)], "hint {hint:?}");
        }
    }

    #[test]
    fn codex_marker() {
        let sc = scan(&screen("› explain the relay\n\n• It forwards webhooks"), None);
        assert_eq!(sc.rows, [(0, "explain the relay".to_string())]);
    }
}
