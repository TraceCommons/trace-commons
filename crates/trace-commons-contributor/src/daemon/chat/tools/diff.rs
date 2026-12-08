//! Unified diff builder and forgiving exact-match editor for Gateway Chat file tools.
//!
//! Edit matching passes and miss hints are ported in behaviour from opencode's
//! `tool/plugin/edit.ts` (MIT).

/// Errors returned by [`apply_edits`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    NotFound { hint: Option<String> },
    Ambiguous { count: usize },
    NoChange,
}

/// Build a compact single-hunk unified diff between `old` and `new`, trimming
/// common prefix and suffix lines with 3 lines of surrounding context.
#[must_use]
pub fn single_hunk_unified(rel_path: &str, old: &str, new: &str) -> String {
    let old_lines: Vec<&str> = split_lines_keep_empty(old);
    let new_lines: Vec<&str> = split_lines_keep_empty(new);

    let mut prefix = 0;
    while prefix < old_lines.len()
        && prefix < new_lines.len()
        && old_lines[prefix] == new_lines[prefix]
    {
        prefix += 1;
    }

    let mut suffix = 0;
    while suffix < (old_lines.len() - prefix)
        && suffix < (new_lines.len() - prefix)
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }

    if prefix == old_lines.len() && prefix == new_lines.len() {
        return format!("--- a/{rel_path}\n+++ b/{rel_path}\n");
    }

    let ctx = 3usize;
    let old_start = prefix.saturating_sub(ctx);
    let new_start = prefix.saturating_sub(ctx);
    let old_change_end = old_lines.len() - suffix;
    let new_change_end = new_lines.len() - suffix;
    let old_end = (old_change_end + ctx).min(old_lines.len());
    let new_end = (new_change_end + ctx).min(new_lines.len());

    let old_count = old_end - old_start;
    let new_count = new_end - new_start;

    let mut out = String::new();
    out.push_str(&format!("--- a/{rel_path}\n+++ b/{rel_path}\n"));
    out.push_str(&format!(
        "@@ -{},{} +{},{} @@\n",
        old_start + 1,
        old_count,
        new_start + 1,
        new_count
    ));
    for line in &old_lines[old_start..prefix] {
        out.push(' ');
        out.push_str(line);
        out.push('\n');
    }
    for line in &old_lines[prefix..old_change_end] {
        out.push('-');
        out.push_str(line);
        out.push('\n');
    }
    for line in &new_lines[prefix..new_change_end] {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    for line in &old_lines[old_change_end..old_end] {
        out.push(' ');
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn split_lines_keep_empty(s: &str) -> Vec<&str> {
    if s.is_empty() {
        return Vec::new();
    }
    s.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}

/// Apply `(old_text, new_text)` edits sequentially using a 3-pass strategy
/// (ported from opencode's `tool/plugin/edit.ts`, MIT):
/// 1. Exact match after normalizing CRLF to LF (preserving target line endings).
/// 2. Look-alike punctuation/whitespace one-for-one swap.
/// 3. Whole-line match ignoring trailing whitespace.
pub fn apply_edits(content: &str, edits: &[(String, String)]) -> Result<String, EditError> {
    if edits.is_empty() {
        return Err(EditError::NoChange);
    }
    let mut current = content.to_string();
    for (old_text, new_text) in edits {
        if old_text.is_empty() {
            return Err(EditError::NotFound { hint: None });
        }
        current = apply_single_edit(&current, old_text, new_text)?;
    }
    if current == content {
        return Err(EditError::NoChange);
    }
    Ok(current)
}

fn apply_single_edit(content: &str, old_text: &str, new_text: &str) -> Result<String, EditError> {
    // Build an LF-normalized view together with a mapping from each LF-view
    // byte index back to the original byte index in `content`.
    let (lf_view, orig_offsets) = to_lf_with_map(content);
    let old_lf = old_text.replace("\r\n", "\n");
    let new_lf = new_text.replace("\r\n", "\n");

    // Pass 1: exact match on LF-normalized view.
    let matches_p1 = find_all_byte_ranges(&lf_view, &old_lf);
    if !matches_p1.is_empty() {
        return replace_unique(content, &orig_offsets, &matches_p1, &new_lf);
    }

    // Pass 2: look-alike character normalization (1 char -> 1 char, char-aligned).
    let (norm_content, norm_char_to_lf_byte) = normalize_lookalikes(&lf_view);
    let (norm_old, _) = normalize_lookalikes(&old_lf);
    let matches_p2_norm = find_all_byte_ranges(&norm_content, &norm_old);
    if !matches_p2_norm.is_empty() {
        let mut lf_ranges = Vec::with_capacity(matches_p2_norm.len());
        for (ns, ne) in matches_p2_norm {
            let start_char = norm_content[..ns].chars().count();
            let end_char = norm_content[..ne].chars().count();
            let lf_s = norm_char_to_lf_byte[start_char];
            let lf_e = norm_char_to_lf_byte[end_char];
            lf_ranges.push((lf_s, lf_e));
        }
        return replace_unique(content, &orig_offsets, &lf_ranges, &new_lf);
    }

    // Pass 3: whole-line match ignoring trailing whitespace.
    let matches_p3 = find_trimmed_line_matches(&lf_view, &old_lf);
    if !matches_p3.is_empty() {
        return replace_unique(content, &orig_offsets, &matches_p3, &new_lf);
    }

    Err(EditError::NotFound {
        hint: miss_hint(content, old_text, new_text),
    })
}

fn replace_unique(
    content: &str,
    orig_offsets: &[usize],
    lf_ranges: &[(usize, usize)],
    new_lf: &str,
) -> Result<String, EditError> {
    if lf_ranges.len() > 1 {
        return Err(EditError::Ambiguous {
            count: lf_ranges.len(),
        });
    }
    let (lf_s, lf_e) = lf_ranges[0];
    let orig_s = orig_offsets[lf_s];
    let orig_e = orig_offsets[lf_e];
    let matched_slice = &content[orig_s..orig_e];

    // Preserve the line ending style of the replaced region (falling back to
    // the file's dominant style if the matched region is single-line).
    let use_crlf = if matched_slice.contains("\r\n") {
        true
    } else if matched_slice.contains('\n') {
        false
    } else {
        content.contains("\r\n")
    };
    let replacement = if use_crlf {
        new_lf.replace('\n', "\r\n")
    } else {
        new_lf.to_string()
    };

    let mut out = String::with_capacity(content.len() - (orig_e - orig_s) + replacement.len());
    out.push_str(&content[..orig_s]);
    out.push_str(&replacement);
    out.push_str(&content[orig_e..]);
    Ok(out)
}

/// Convert `s` to LF-only while recording for every byte index in the LF view
/// (plus the sentinel end) its corresponding byte offset in `s`.
fn to_lf_with_map(s: &str) -> (String, Vec<usize>) {
    let bytes = s.as_bytes();
    let mut lf = String::with_capacity(s.len());
    let mut map = Vec::with_capacity(s.len() + 1);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            map.push(i);
            lf.push('\n');
            i += 2;
        } else {
            let ch = s[i..].chars().next().unwrap();
            let len = ch.len_utf8();
            for b in 0..len {
                map.push(i + b);
            }
            lf.push(ch);
            i += len;
        }
    }
    map.push(bytes.len());
    (lf, map)
}

fn find_all_byte_ranges(haystack: &str, needle: &str) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        ranges.push((abs, abs + needle.len()));
        start = abs + needle.len().max(1);
    }
    ranges
}

/// One-for-one look-alike character normalization, returning the normalized
/// string and a char-index -> original-byte-offset map (with sentinel end).
fn normalize_lookalikes(s: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(s.len());
    let mut offsets = Vec::with_capacity(s.chars().count() + 1);
    for (byte_idx, ch) in s.char_indices() {
        offsets.push(byte_idx);
        let mapped = match ch {
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
            '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
            | '\u{2212}' => '-',
            '\u{00A0}' | '\u{2002}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => ' ',
            other => other,
        };
        out.push(mapped);
    }
    offsets.push(s.len());
    (out, offsets)
}

/// Match whole lines in `lf_view` ignoring trailing horizontal whitespace.
fn find_trimmed_line_matches(lf_view: &str, old_lf: &str) -> Vec<(usize, usize)> {
    let target_lines: Vec<&str> = old_lf.split('\n').map(|l| l.trim_end()).collect();
    if target_lines.is_empty() {
        return Vec::new();
    }

    // Collect (line_start_byte, line_end_byte_without_nl, trimmed_line).
    let mut lines: Vec<(usize, usize, &str)> = Vec::new();
    let mut pos = 0;
    for part in lf_view.split('\n') {
        let end = pos + part.len();
        lines.push((pos, end, part.trim_end()));
        pos = end + 1;
    }

    let n = target_lines.len();
    if lines.len() < n {
        return Vec::new();
    }

    let mut matches = Vec::new();
    let mut i = 0;
    while i + n <= lines.len() {
        let ok = (0..n).all(|k| lines[i + k].2 == target_lines[k]);
        if ok {
            let range_start = lines[i].0;
            let range_end = lines[i + n - 1].1;
            matches.push((range_start, range_end));
            i += n;
        } else {
            i += 1;
        }
    }
    matches
}

/// Produce a diagnostic hint when `old_text` fails to match (ported from
/// opencode's `tool/plugin/edit.ts`, MIT).
#[must_use]
pub fn miss_hint(content: &str, old_text: &str, new_text: &str) -> Option<String> {
    let lf_content = content.replace("\r\n", "\n");
    let (norm_content, _) = normalize_lookalikes(&lf_content);

    // 1. Check if `new_text` (>= 20 non-space chars) is already present.
    let non_space = new_text.chars().filter(|c| !c.is_whitespace()).count();
    if non_space >= 20 {
        let (norm_new, _) = normalize_lookalikes(&new_text.replace("\r\n", "\n"));
        if norm_content.contains(&norm_new) {
            return Some(
                "new_text is already in the file, so this edit may already be applied".to_string(),
            );
        }
    }

    // 2. Vote on the closest start line using whitespace-stripped lines that
    //    contain at least one alphanumeric character.
    let old_lines: Vec<String> = old_text
        .replace("\r\n", "\n")
        .split('\n')
        .map(strip_all_ws)
        .collect();
    let file_lines: Vec<&str> = lf_content.split('\n').collect();
    let file_stripped: Vec<String> = file_lines.iter().map(|l| strip_all_ws(l)).collect();

    let voting_indices: Vec<usize> = old_lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.chars().any(char::is_alphanumeric))
        .map(|(i, _)| i)
        .collect();
    if voting_indices.is_empty() {
        return None;
    }

    let mut votes: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for &old_idx in &voting_indices {
        let needle = &old_lines[old_idx];
        for (file_idx, cand) in file_stripped.iter().enumerate() {
            if cand == needle && file_idx >= old_idx {
                let start = file_idx - old_idx;
                votes.entry(start).or_default().push(file_idx);
            }
        }
    }

    let needed = voting_indices.len().div_ceil(2);
    let best = votes
        .into_iter()
        .filter(|(_, matched)| matched.len() >= needed)
        .max_by_key(|(start, matched)| (matched.len(), std::cmp::Reverse(*start)))?;

    let mut matched_lines = best.1;
    matched_lines.sort_unstable();
    let first = *matched_lines.first()?;
    let last = *matched_lines.last()?;
    let span_end = (last + 1).min(first + 12).min(file_lines.len());

    let mut out = String::from("Closest matching lines:\n");
    for (offset, line) in file_lines[first..span_end].iter().enumerate() {
        let line_no = first + offset + 1;
        let truncated: String = line.chars().take(200).collect();
        out.push_str(&format!("{line_no}: {truncated}\n"));
    }
    Some(out.trim_end().to_string())
}

fn strip_all_ws(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}
