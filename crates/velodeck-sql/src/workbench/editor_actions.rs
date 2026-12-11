use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorTextEdit {
    pub replace_range: Range<usize>,
    pub replacement: String,
    pub new_selection: Range<usize>,
    pub new_reversed: bool,
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn normalize_range(s: &str, start: usize, end: usize) -> (usize, usize) {
    let a = clamp_char_boundary(s, start.min(end));
    let b = clamp_char_boundary(s, start.max(end));
    (a, b)
}

/// Returns `(block_start, block_end)` covering all lines touched by `sel_start..sel_end`,
/// without including a trailing empty line when a multi-line selection ends right after `\n`.
fn affected_lines_range(text: &str, sel_start: usize, sel_end: usize) -> (usize, usize) {
    let block_start = text[..sel_start].rfind('\n').map_or(0, |i| i + 1);
    let eff_end = if sel_end > sel_start && text[..sel_end].ends_with('\n') {
        sel_end - 1
    } else {
        sel_end
    };
    let eff_end = eff_end.max(block_start);
    let block_end = text[eff_end..]
        .find('\n')
        .map_or(text.len(), |i| eff_end + i);
    (block_start, block_end)
}

#[derive(Clone, Copy)]
struct LineMap {
    orig_start: usize,
    orig_end: usize,
    edit_col: usize,
    delta: isize,
}

fn map_offset_through_lines(
    offset: usize,
    block_start: usize,
    replacement_len: usize,
    maps: &[LineMap],
) -> usize {
    for m in maps {
        if offset >= m.orig_start && offset <= m.orig_end {
            let rel = offset - m.orig_start;
            if rel < m.edit_col {
                return (offset as isize + cumulative_delta_before(maps, m.orig_start))
                    .max(block_start as isize) as usize;
            }
            let base = cumulative_delta_before(maps, m.orig_start);
            let line_adj = if m.delta >= 0 {
                m.delta
            } else {
                let removed = -m.delta;
                let dist_after_edit = (rel - m.edit_col) as isize;
                -(removed.min(dist_after_edit))
            };
            return (offset as isize + base + line_adj).max(m.orig_start as isize + base) as usize;
        }
    }
    block_start + replacement_len
}

fn cumulative_delta_before(maps: &[LineMap], line_orig_start: usize) -> isize {
    maps.iter()
        .take_while(|m| m.orig_start < line_orig_start)
        .map(|m| m.delta)
        .sum()
}

/// Toggles line comments (`-- ` for SQL or `# ` for Redis CLI) across all lines intersecting
/// `sel_start..sel_end`.
pub fn toggle_line_comments(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    reversed: bool,
    comment_prefix: &str,
) -> Option<EditorTextEdit> {
    let prefix_token = comment_prefix.trim_end();
    if prefix_token.is_empty() {
        return None;
    }
    let (sel_start, sel_end) = normalize_range(text, sel_start, sel_end);
    let (block_start, block_end) = affected_lines_range(text, sel_start, sel_end);
    let block = &text[block_start..block_end];
    let trailing_newline_selected = sel_end > sel_start && sel_end == block_end + 1;

    let raw_lines: Vec<&str> = block.split('\n').collect();
    let lines: Vec<(&str, bool)> = raw_lines
        .iter()
        .map(|l| match l.strip_suffix('\r') {
            Some(clean) => (clean, true),
            None => (*l, false),
        })
        .collect();

    let all_blank = lines.iter().all(|(l, _)| l.trim().is_empty());
    let should_uncomment = !all_blank
        && lines
            .iter()
            .filter(|(l, _)| !l.trim().is_empty())
            .all(|(l, _)| l.trim_start().starts_with(prefix_token));

    let min_indent = if all_blank || should_uncomment {
        0
    } else {
        lines
            .iter()
            .filter(|(l, _)| !l.trim().is_empty())
            .map(|(l, _)| l.len() - l.trim_start().len())
            .min()
            .unwrap_or(0)
    };

    let mut replacement = String::with_capacity(block.len() + lines.len() * comment_prefix.len());
    let mut maps = Vec::with_capacity(lines.len());
    let mut cursor_orig = block_start;

    for (idx, &(line, has_cr)) in lines.iter().enumerate() {
        let raw_len = line.len() + usize::from(has_cr);
        let orig_start = cursor_orig;
        let orig_end = orig_start + raw_len;

        let (new_line, edit_col, delta): (String, usize, isize) = if should_uncomment {
            if line.trim().is_empty() {
                (line.to_string(), 0, 0)
            } else {
                let indent = line.len() - line.trim_start().len();
                let after = &line[indent..];
                let rest = after.strip_prefix(prefix_token).unwrap_or(after);
                let remove_len = prefix_token.len()
                    + usize::from(rest.starts_with(' ') && comment_prefix.ends_with(' '));
                let mut out = String::with_capacity(line.len().saturating_sub(remove_len));
                out.push_str(&line[..indent]);
                out.push_str(&line[indent + remove_len..]);
                (out, indent, -(remove_len as isize))
            }
        } else if !all_blank && line.trim().is_empty() {
            (line.to_string(), 0, 0)
        } else {
            let pos = min_indent.min(line.len());
            let mut out = String::with_capacity(line.len() + comment_prefix.len());
            out.push_str(&line[..pos]);
            out.push_str(comment_prefix);
            out.push_str(&line[pos..]);
            (out, pos, comment_prefix.len() as isize)
        };

        replacement.push_str(&new_line);
        if has_cr {
            replacement.push('\r');
        }
        if idx + 1 < lines.len() {
            replacement.push('\n');
        }

        maps.push(LineMap {
            orig_start,
            orig_end,
            edit_col,
            delta,
        });
        cursor_orig = orig_end + 1;
    }

    let new_start = map_offset_through_lines(sel_start, block_start, replacement.len(), &maps);
    let new_end = if sel_start == sel_end {
        new_start
    } else if trailing_newline_selected {
        block_start + replacement.len() + 1
    } else {
        map_offset_through_lines(sel_end, block_start, replacement.len(), &maps)
    };

    Some(EditorTextEdit {
        replace_range: block_start..block_end,
        replacement,
        new_selection: new_start.min(new_end)..new_start.max(new_end),
        new_reversed: reversed && new_start != new_end,
    })
}

/// Toggles `/* ... */` block comments around the selection (or the surrounding block / caret).
pub fn toggle_block_comment(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    reversed: bool,
) -> EditorTextEdit {
    let (sel_start, sel_end) = normalize_range(text, sel_start, sel_end);

    if sel_start < sel_end {
        let selected = &text[sel_start..sel_end];
        let trimmed = selected.trim();
        if trimmed.starts_with("/*") && trimmed.ends_with("*/") && trimmed.len() >= 4 {
            let lead_ws = selected.len() - selected.trim_start().len();
            let trail_ws = selected.len() - selected.trim_end().len();
            let mut inner = &trimmed[2..trimmed.len() - 2];
            if inner.starts_with(' ') && inner.ends_with(' ') && inner.len() >= 2 {
                inner = &inner[1..inner.len() - 1];
            } else if inner.starts_with(' ') {
                inner = &inner[1..];
            } else if inner.ends_with(' ') {
                inner = &inner[..inner.len() - 1];
            }
            let replacement = format!(
                "{}{}{}",
                &selected[..lead_ws],
                inner,
                &selected[selected.len() - trail_ws..]
            );
            let new_end = sel_start + replacement.len();
            return EditorTextEdit {
                replace_range: sel_start..sel_end,
                replacement,
                new_selection: sel_start..new_end,
                new_reversed: reversed,
            };
        }

        // Check immediately surrounding `/* ` and ` */`
        let open_len = if text[..sel_start].ends_with("/* ") {
            3
        } else if text[..sel_start].ends_with("/*") {
            2
        } else {
            0
        };
        let close_len = if text[sel_end..].starts_with(" */") {
            3
        } else if text[sel_end..].starts_with("*/") {
            2
        } else {
            0
        };
        if open_len > 0 && close_len > 0 {
            let new_start = sel_start - open_len;
            let new_end = new_start + selected.len();
            return EditorTextEdit {
                replace_range: new_start..(sel_end + close_len),
                replacement: selected.to_string(),
                new_selection: new_start..new_end,
                new_reversed: reversed,
            };
        }

        let replacement = format!("/* {selected} */");
        let inner_start = sel_start + 3;
        let inner_end = inner_start + selected.len();
        return EditorTextEdit {
            replace_range: sel_start..sel_end,
            replacement,
            new_selection: inner_start..inner_end,
            new_reversed: reversed,
        };
    }

    // No selection: check if caret is inside an enclosing `/* ... */`
    if let Some(open_rel) = text[..sel_start].rfind("/*") {
        let between_before = &text[open_rel + 2..sel_start];
        if !between_before.contains("*/") {
            if let Some(close_rel) = text[sel_start..].find("*/") {
                let close_abs = sel_start + close_rel;
                let inner_raw = &text[open_rel + 2..close_abs];
                let trim_left = usize::from(inner_raw.starts_with(' '));
                let trim_right = usize::from(inner_raw.len() > trim_left && inner_raw.ends_with(' '));
                let inner = &inner_raw[trim_left..inner_raw.len() - trim_right];
                let caret_rel = sel_start.saturating_sub(open_rel + 2 + trim_left).min(inner.len());
                let new_caret = open_rel + caret_rel;
                return EditorTextEdit {
                    replace_range: open_rel..(close_abs + 2),
                    replacement: inner.to_string(),
                    new_selection: new_caret..new_caret,
                    new_reversed: false,
                };
            }
        }
    }

    EditorTextEdit {
        replace_range: sel_start..sel_start,
        replacement: "/*  */".to_string(),
        new_selection: (sel_start + 3)..(sel_start + 3),
        new_reversed: false,
    }
}

/// Duplicates the selected text inline, or duplicates the current line below when nothing is selected.
pub fn duplicate_line_or_selection(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    reversed: bool,
) -> EditorTextEdit {
    let (sel_start, sel_end) = normalize_range(text, sel_start, sel_end);
    if sel_start < sel_end {
        let selected = &text[sel_start..sel_end];
        let new_start = sel_end;
        let new_end = sel_end + selected.len();
        return EditorTextEdit {
            replace_range: sel_end..sel_end,
            replacement: selected.to_string(),
            new_selection: new_start..new_end,
            new_reversed: reversed,
        };
    }

    let line_start = text[..sel_start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[sel_start..]
        .find('\n')
        .map_or(text.len(), |i| sel_start + i);
    let raw_line = &text[line_start..line_end];
    let has_cr = raw_line.ends_with('\r');
    let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
    let col = sel_start.saturating_sub(line_start).min(line.len());
    let nl = if has_cr { "\r\n" } else { "\n" };
    let new_caret = line_end + nl.len() + col;

    EditorTextEdit {
        replace_range: line_end..line_end,
        replacement: format!("{nl}{line}"),
        new_selection: new_caret..new_caret,
        new_reversed: false,
    }
}

/// Deletes all lines intersecting `sel_start..sel_end`.
pub fn delete_lines(text: &str, sel_start: usize, sel_end: usize) -> Option<EditorTextEdit> {
    if text.is_empty() {
        return None;
    }
    let (sel_start, sel_end) = normalize_range(text, sel_start, sel_end);
    let (block_start, block_end) = affected_lines_range(text, sel_start, sel_end);
    let col = sel_start.saturating_sub(block_start);

    if block_end < text.len() {
        let next_start = block_end + 1;
        let next_end = text[next_start..]
            .find('\n')
            .map_or(text.len(), |i| next_start + i);
        let next_line = text[next_start..next_end]
            .strip_suffix('\r')
            .unwrap_or(&text[next_start..next_end]);
        let new_caret = block_start + col.min(next_line.len());
        Some(EditorTextEdit {
            replace_range: block_start..next_start,
            replacement: String::new(),
            new_selection: new_caret..new_caret,
            new_reversed: false,
        })
    } else if block_start > 0 {
        let sep_start = if text[..block_start - 1].ends_with('\r') {
            block_start - 2
        } else {
            block_start - 1
        };
        let prev_start = text[..sep_start].rfind('\n').map_or(0, |i| i + 1);
        let prev_line = &text[prev_start..sep_start];
        let new_caret = prev_start + col.min(prev_line.len());
        Some(EditorTextEdit {
            replace_range: sep_start..block_end,
            replacement: String::new(),
            new_selection: new_caret..new_caret,
            new_reversed: false,
        })
    } else {
        Some(EditorTextEdit {
            replace_range: 0..text.len(),
            replacement: String::new(),
            new_selection: 0..0,
            new_reversed: false,
        })
    }
}

/// Moves all lines intersecting `sel_start..sel_end` up by one line.
pub fn move_lines_up(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    reversed: bool,
) -> Option<EditorTextEdit> {
    let (sel_start, sel_end) = normalize_range(text, sel_start, sel_end);
    let (block_start, block_end) = affected_lines_range(text, sel_start, sel_end);
    if block_start == 0 {
        return None;
    }
    let prev_sep_start = if block_start >= 2 && text[..block_start - 1].ends_with('\r') {
        block_start - 2
    } else {
        block_start - 1
    };
    let sep = &text[prev_sep_start..block_start];
    let prev_start = text[..prev_sep_start].rfind('\n').map_or(0, |i| i + 1);
    let prev_line = &text[prev_start..prev_sep_start];

    let block_raw = &text[block_start..block_end];
    let block_has_cr = block_raw.ends_with('\r');
    let block_clean = block_raw.strip_suffix('\r').unwrap_or(block_raw);

    let mut replacement =
        String::with_capacity(block_clean.len() + sep.len() + prev_line.len() + 1);
    replacement.push_str(block_clean);
    replacement.push_str(sep);
    replacement.push_str(prev_line);
    if block_has_cr {
        replacement.push('\r');
    }

    let shift = prev_line.len() + sep.len();
    let new_start = sel_start.saturating_sub(shift);
    let new_end = if sel_end > block_end {
        // Trailing newline selection ended at `block_end + 1`
        prev_start + block_clean.len() + sep.len()
    } else {
        sel_end.saturating_sub(shift)
    };

    Some(EditorTextEdit {
        replace_range: prev_start..block_end,
        replacement,
        new_selection: new_start..new_end.max(new_start),
        new_reversed: reversed && new_start != new_end,
    })
}

/// Moves all lines intersecting `sel_start..sel_end` down by one line.
pub fn move_lines_down(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    reversed: bool,
) -> Option<EditorTextEdit> {
    let (sel_start, sel_end) = normalize_range(text, sel_start, sel_end);
    let (block_start, block_end) = affected_lines_range(text, sel_start, sel_end);
    if block_end >= text.len() {
        return None;
    }

    let block_raw = &text[block_start..block_end];
    let block_clean = block_raw.strip_suffix('\r').unwrap_or(block_raw);
    let sep_start = block_start + block_clean.len();
    let sep = &text[sep_start..block_end + 1];

    let next_start = block_end + 1;
    let next_end = text[next_start..]
        .find('\n')
        .map_or(text.len(), |i| next_start + i);
    let next_raw = &text[next_start..next_end];
    let next_has_cr = next_raw.ends_with('\r');
    let next_clean = next_raw.strip_suffix('\r').unwrap_or(next_raw);

    let mut replacement =
        String::with_capacity(next_clean.len() + sep.len() + block_clean.len() + 1);
    replacement.push_str(next_clean);
    replacement.push_str(sep);
    replacement.push_str(block_clean);
    if next_has_cr {
        replacement.push('\r');
    }

    let shift = next_clean.len() + sep.len();
    let new_start = sel_start + shift;
    let new_end = if sel_end > block_end {
        (block_start + replacement.len() + 1).min(text.len())
    } else {
        sel_end + shift
    };

    Some(EditorTextEdit {
        replace_range: block_start..next_end,
        replacement,
        new_selection: new_start..new_end.max(new_start),
        new_reversed: reversed && new_start != new_end,
    })
}

/// Expands selection to full line(s), extending by one additional line when full lines are already selected.
pub fn select_line_range(text: &str, sel_start: usize, sel_end: usize) -> Range<usize> {
    let (sel_start, sel_end) = normalize_range(text, sel_start, sel_end);
    let block_start = text[..sel_start].rfind('\n').map_or(0, |i| i + 1);
    if sel_end > sel_start
        && sel_start == block_start
        && text[..sel_end].ends_with('\n')
        && sel_end < text.len()
    {
        let next_end = text[sel_end..]
            .find('\n')
            .map_or(text.len(), |i| sel_end + i + 1);
        return block_start..next_end;
    }
    let eff_end = if sel_end > sel_start && text[..sel_end].ends_with('\n') {
        sel_end - 1
    } else {
        sel_end
    };
    let line_end = text[eff_end..]
        .find('\n')
        .map_or(text.len(), |i| eff_end + i + 1);
    block_start..line_end
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Toggles UPPERCASE / lowercase on the active selection, or on the word under the caret.
pub fn toggle_case(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    reversed: bool,
) -> Option<EditorTextEdit> {
    let (sel_start, sel_end) = normalize_range(text, sel_start, sel_end);
    let (range, keep_selection) = if sel_start < sel_end {
        (sel_start..sel_end, true)
    } else {
        let mut start = sel_start;
        for (rel_i, ch) in text[..sel_start].char_indices().rev() {
            if is_word_char(ch) {
                start = rel_i;
            } else {
                break;
            }
        }
        let mut end = sel_start;
        for (rel_i, ch) in text[sel_start..].char_indices() {
            if is_word_char(ch) {
                end = sel_start + rel_i + ch.len_utf8();
            } else {
                break;
            }
        }
        if start == end {
            return None;
        }
        (start..end, false)
    };

    let slice = &text[range.clone()];
    if !slice.chars().any(|c| c.is_alphabetic()) {
        return None;
    }
    let replacement = if slice.chars().any(|c| c.is_lowercase()) {
        slice.to_uppercase()
    } else {
        slice.to_lowercase()
    };
    if replacement == slice {
        return None;
    }

    let new_selection = if keep_selection {
        range.start..(range.start + replacement.len())
    } else {
        let caret = sel_start.min(range.start + replacement.len());
        caret..caret
    };

    Some(EditorTextEdit {
        replace_range: range,
        replacement,
        new_selection,
        new_reversed: reversed && keep_selection,
    })
}
