use crate::db;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const FORMAT_VERSION: u32 = 2;

#[derive(Serialize)]
pub struct ExportResult {
    pub count: usize,
    pub tree_count: usize,
    pub board_count: usize,
    pub directory: String,
}

#[derive(Serialize, Deserialize, Clone)]
struct ManifestNote {
    uid: String,
    title: String,
    parent_uid: Option<String>,
    board_only: bool,
    ai_visibility: String,
    path: String,
    source_hash: String,
    export_hash: String,
    #[serde(default)]
    links: Vec<ManifestLink>,
}

#[derive(Serialize, Deserialize, Clone)]
struct ManifestLink {
    target_uid: String,
    target_path: String,
    text: String,
}

#[derive(Serialize, Deserialize, Clone)]
struct ManifestBoard {
    uid: String,
    name: String,
    position: i64,
    columns: Vec<ManifestColumn>,
}

#[derive(Serialize, Deserialize, Clone)]
struct ManifestColumn {
    uid: String,
    name: String,
    position: i64,
    cards: Vec<ManifestCard>,
}

#[derive(Serialize, Deserialize, Clone)]
struct ManifestCard {
    uid: String,
    note_uid: String,
    position: i64,
}

#[derive(Serialize, Deserialize, Clone)]
struct Manifest {
    format_version: u32,
    app_version: String,
    exported_at: i64,
    excluded_private: bool,
    notes: Vec<ManifestNote>,
    boards: Vec<ManifestBoard>,
}

#[derive(Default, Clone)]
struct NotableMeta {
    uid: Option<String>,
    title: Option<String>,
    parent_uid: Option<String>,
    parent_present: bool,
    board_only: Option<bool>,
    ai_visibility: Option<String>,
    board_uid: Option<String>,
    column_uid: Option<String>,
}

#[derive(Clone)]
struct ScannedFile {
    path: String,
    hash: String,
    body: String,
    meta: NotableMeta,
}

#[derive(Serialize, Clone)]
pub struct ImportSummary {
    pub new_notes: usize,
    pub updated_notes: usize,
    pub kept_db: usize,
    pub conflicts: usize,
    pub missing_files: usize,
    pub unchanged: usize,
    pub external_files: usize,
    pub new_boards: usize,
    pub changed_boards: usize,
    pub unresolved_links: usize,
}

#[derive(Serialize, Clone)]
pub struct ImportNotePreview {
    pub uid: String,
    pub title: String,
    pub action: String,
    pub path: String,
    pub reason: String,
    pub db_changed: bool,
    pub file_changed: bool,
}

#[derive(Serialize, Clone)]
pub struct ImportBoardPreview {
    pub uid: String,
    pub name: String,
    pub action: String,
    pub reason: String,
}

#[derive(Serialize, Clone)]
pub struct ImportPreview {
    pub format_version: u32,
    pub exported_at: i64,
    pub notes: Vec<ImportNotePreview>,
    pub boards: Vec<ImportBoardPreview>,
    pub new_files: Vec<String>,
    pub warnings: Vec<String>,
    pub summary: ImportSummary,
}

#[derive(Serialize, Clone)]
pub struct ImportResult {
    pub created_notes: usize,
    pub updated_notes: usize,
    pub copied_notes: usize,
    pub created_boards: usize,
    pub updated_boards: usize,
    pub unresolved_links: usize,
    pub warnings: Vec<String>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn line_end(s: &str, start: usize) -> usize {
    match s[start..].find('\n') {
        Some(pos) => start + pos + 1,
        None => s.len(),
    }
}

struct FmSpan {
    body_start: usize,
    close_start: usize,
    close_end: usize,
}

fn frontmatter_span(s: &str) -> Option<FmSpan> {
    let first_end = line_end(s, 0);
    if s[..first_end].trim_end() != "---" {
        return None;
    }
    let mut pos = first_end;
    while pos < s.len() {
        let end = line_end(s, pos);
        if s[pos..end].trim_end() == "---" {
            return Some(FmSpan {
                body_start: first_end,
                close_start: pos,
                close_end: end,
            });
        }
        pos = end;
    }
    None
}

fn yaml_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string())
}

fn build_export_file(content: &str, meta: &NotableMeta) -> String {
    let mut lines = String::new();
    lines.push_str(&format!(
        "notable_id: {}\n",
        yaml_string(meta.uid.as_deref().unwrap_or(""))
    ));
    lines.push_str(&format!(
        "notable_title: {}\n",
        yaml_string(meta.title.as_deref().unwrap_or(""))
    ));
    let parent = match meta.parent_uid.as_deref() {
        Some(uid) => yaml_string(uid),
        None => "null".to_string(),
    };
    lines.push_str(&format!("notable_parent: {parent}\n"));
    lines.push_str(&format!(
        "notable_kind: {}\n",
        if meta.board_only.unwrap_or(false) {
            "\"board\""
        } else {
            "\"note\""
        }
    ));
    lines.push_str(&format!(
        "notable_ai_visibility: {}\n",
        yaml_string(meta.ai_visibility.as_deref().unwrap_or("inherit"))
    ));
    if let Some(board_uid) = meta.board_uid.as_deref() {
        lines.push_str(&format!("notable_board: {}\n", yaml_string(board_uid)));
    }
    if let Some(column_uid) = meta.column_uid.as_deref() {
        lines.push_str(&format!("notable_column: {}\n", yaml_string(column_uid)));
    }
    if let Some(span) = frontmatter_span(content) {
        let mut out = String::with_capacity(content.len() + lines.len());
        out.push_str(&content[..span.body_start]);
        out.push_str(&lines);
        out.push_str(&content[span.body_start..]);
        out
    } else {
        format!("---\n{lines}---\n{content}")
    }
}

fn parse_yaml_scalar(value: &str) -> Option<String> {
    let v = value.trim();
    if v.is_empty() || v == "null" || v == "~" {
        return None;
    }
    if v.starts_with('"') {
        if let Ok(s) = serde_json::from_str::<String>(v) {
            return Some(s);
        }
    }
    if v.starts_with('\'') && v.ends_with('\'') && v.len() >= 2 {
        return Some(v[1..v.len() - 1].replace("''", "'"));
    }
    Some(v.to_string())
}

fn parse_frontmatter_meta(s: &str) -> (NotableMeta, String) {
    let Some(span) = frontmatter_span(s) else {
        return (NotableMeta::default(), s.to_string());
    };
    let fm = &s[span.body_start..span.close_start];
    let mut meta = NotableMeta::default();
    let mut kept = String::new();
    let mut found_notable = false;
    for line in fm.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let Some(colon) = trimmed.find(':') else {
            kept.push_str(line);
            continue;
        };
        let key = trimmed[..colon].trim();
        let raw = trimmed[colon + 1..].trim();
        match key {
            "notable_id" => {
                found_notable = true;
                meta.uid = parse_yaml_scalar(raw);
            }
            "notable_title" => {
                found_notable = true;
                meta.title = parse_yaml_scalar(raw);
            }
            "notable_parent" => {
                found_notable = true;
                meta.parent_present = true;
                meta.parent_uid = parse_yaml_scalar(raw);
            }
            "notable_kind" => {
                found_notable = true;
                if let Some(v) = parse_yaml_scalar(raw) {
                    meta.board_only = Some(v == "board");
                }
            }
            "notable_ai_visibility" => {
                found_notable = true;
                if let Some(v) = parse_yaml_scalar(raw) {
                    meta.ai_visibility = Some(db::normalize_ai_visibility(&v).to_string());
                }
            }
            "notable_board" => {
                found_notable = true;
                meta.board_uid = parse_yaml_scalar(raw);
            }
            "notable_column" => {
                found_notable = true;
                meta.column_uid = parse_yaml_scalar(raw);
            }
            _ => kept.push_str(line),
        }
    }
    if !found_notable {
        return (NotableMeta::default(), s.to_string());
    }
    let has_user_fm = kept.lines().any(|l| !l.trim().is_empty());
    let body = if has_user_fm {
        format!(
            "{}{}{}",
            &s[..span.body_start],
            kept,
            &s[span.close_start..]
        )
    } else {
        s[span.close_end..].to_string()
    };
    (meta, body)
}

fn sanitize_name(title: &str, fallback: &str) -> String {
    let cleaned: String = title
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.').trim();
    let mut base: String = if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.chars().take(80).collect()
    };
    while base.ends_with('.') || base.ends_with(' ') {
        base.pop();
    }
    if base.is_empty() {
        base = fallback.to_string();
    }
    let upper = base.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit());
    if reserved {
        base.push('_');
    }
    base
}

fn unique_export_base(
    dir: &Path,
    title: &str,
    fallback: &str,
    used: &mut HashSet<String>,
) -> String {
    let base = sanitize_name(title, fallback);
    let mut n = 1;
    loop {
        let candidate = if n == 1 {
            base.clone()
        } else {
            format!("{base} ({n})")
        };
        let key = candidate.to_lowercase();
        if !used.contains(&key)
            && !dir.join(format!("{candidate}.md")).exists()
            && !dir.join(&candidate).exists()
        {
            used.insert(key);
            return candidate;
        }
        n += 1;
    }
}

fn escape_wikilink_part(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace(']', "\\]")
        .replace('[', "\\[")
}

fn unescape_wikilink_part(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.peek().copied() {
                if matches!(next, '|' | ']' | '[' | '\\') {
                    out.push(next);
                    chars.next();
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

fn markdown_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
}

fn transform_links_to_wikilinks(
    content: &str,
    id_to_path: &HashMap<i64, String>,
    id_to_uid: &HashMap<i64, String>,
    id_to_title: &HashMap<i64, String>,
    excluded_ids: Option<&HashSet<i64>>,
    links_out: &mut Vec<ManifestLink>,
) -> String {
    let skip_until = frontmatter_span(content).map(|s| s.close_end).unwrap_or(0);
    let parser = Parser::new_ext(content, markdown_options());
    let mut active: Vec<(String, usize, bool)> = Vec::new();
    let mut replacements: Vec<(usize, usize, String)> = Vec::new();
    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::Start(Tag::Link { dest_url, .. }) => {
                active.push((dest_url.to_string(), range.start, false));
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                active.push((dest_url.to_string(), range.start, true));
            }
            Event::End(TagEnd::Link) | Event::End(TagEnd::Image) => {
                let Some((dest, start, is_image)) = active.pop() else {
                    continue;
                };
                if start < skip_until {
                    continue;
                }
                let Some(id_str) = dest.trim().strip_prefix("note:") else {
                    continue;
                };
                let Ok(target_id) = id_str.parse::<i64>() else {
                    continue;
                };
                let end = range.end.max(start);
                if start >= content.len() || end > content.len() || start >= end {
                    continue;
                }
                let source = &content[start..end];
                let inner = source
                    .strip_prefix(if is_image { "![" } else { "[" })
                    .and_then(|rest| rest.find("](").map(|p| rest[..p].trim().to_string()))
                    .filter(|s| !s.is_empty());
                if let Some(target_path) = id_to_path.get(&target_id) {
                    let Some(target_uid) = id_to_uid.get(&target_id) else {
                        let plain = inner.unwrap_or_else(|| {
                            if is_image { "[图片]" } else { "[链接]" }.to_string()
                        });
                        replacements.push((start, end, plain));
                        continue;
                    };
                    let inner = inner.unwrap_or_else(|| {
                        id_to_title
                            .get(&target_id)
                            .cloned()
                            .unwrap_or_else(|| "未命名笔记".to_string())
                    });
                    let path_no_ext = normalize_path(target_path);
                    let replacement = format!(
                        "[[{}|{}]]",
                        escape_wikilink_part(&path_no_ext),
                        escape_wikilink_part(&inner)
                    );
                    links_out.push(ManifestLink {
                        target_uid: target_uid.clone(),
                        target_path: path_no_ext,
                        text: inner,
                    });
                    replacements.push((start, end, replacement));
                } else if excluded_ids
                    .map(|ids| ids.contains(&target_id))
                    .unwrap_or(false)
                {
                    replacements.push((start, end, "[已隐藏笔记]".to_string()));
                } else {
                    let plain = inner.unwrap_or_else(|| {
                        if is_image { "[图片]" } else { "[链接]" }.to_string()
                    });
                    replacements.push((start, end, plain));
                }
            }
            _ => {}
        }
    }
    if replacements.is_empty() {
        return content.to_string();
    }
    replacements.sort_by_key(|r| std::cmp::Reverse(r.0));
    let mut out = content.to_string();
    for (start, end, repl) in replacements {
        out.replace_range(start..end, &repl);
    }
    out
}

fn scan_wikilink_paths(body: &str) -> Vec<(usize, usize, String, String)> {
    let skip_until = frontmatter_span(body).map(|s| s.close_end).unwrap_or(0);
    let parser = Parser::new_ext(body, markdown_options());
    let mut in_code = false;
    let mut segments: Vec<(usize, usize)> = Vec::new();
    let mut current: Option<(usize, usize)> = None;
    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(_)) => {
                if let Some(seg) = current.take() {
                    segments.push(seg);
                }
                in_code = true;
            }
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Code(_) | Event::Html(_) | Event::InlineHtml(_) => {
                if let Some(seg) = current.take() {
                    segments.push(seg);
                }
            }
            Event::Text(_) if !in_code && range.start >= skip_until => {
                if range.start >= body.len() || range.end > body.len() || range.start >= range.end {
                    continue;
                }
                match current {
                    Some((start, end)) if range.start == end => {
                        current = Some((start, range.end));
                    }
                    Some(seg) => {
                        segments.push(seg);
                        current = Some((range.start, range.end));
                    }
                    None => current = Some((range.start, range.end)),
                }
            }
            _ => {}
        }
    }
    if let Some(seg) = current {
        segments.push(seg);
    }
    let mut found = Vec::new();
    for (seg_start, seg_end) in segments {
        let slice = &body[seg_start..seg_end];
        let mut pos = 0;
        while let Some(rel) = slice[pos..].find("[[") {
            let open = pos + rel;
            let Some(close_rel) = slice[open + 2..].find("]]") else {
                break;
            };
            let close = open + 2 + close_rel;
            let inner = &slice[open + 2..close];
            if inner.contains('\n') {
                pos = close + 2;
                continue;
            }
            let mut split_at = None;
            let bytes = inner.as_bytes();
            for i in 0..bytes.len() {
                if bytes[i] == b'|' && (i == 0 || bytes[i - 1] != b'\\') {
                    split_at = Some(i);
                    break;
                }
            }
            let (raw_target, raw_alias) = match split_at {
                Some(i) => (&inner[..i], Some(&inner[i + 1..])),
                None => (inner, None),
            };
            let target = unescape_wikilink_part(raw_target.trim())
                .replace('\\', "/")
                .trim_start_matches("./")
                .trim_start_matches('/')
                .trim_end_matches(".md")
                .trim_end_matches(".markdown")
                .to_string();
            let alias = raw_alias
                .map(|a| unescape_wikilink_part(a.trim()))
                .unwrap_or_default();
            if !target.is_empty() {
                found.push((
                    seg_start + open,
                    seg_start + close + 2,
                    target,
                    alias,
                ));
            }
            pos = close + 2;
        }
    }
    found
}

fn convert_wikilinks_to_note_links(
    body: &str,
    path_to_id: &HashMap<String, i64>,
    id_to_title: &HashMap<i64, String>,
    unresolved: &mut usize,
) -> String {
    let links = scan_wikilink_paths(body);
    if links.is_empty() {
        return body.to_string();
    }
    let mut replacements = Vec::new();
    for (start, end, target, alias) in links {
        // 接受不带 .md 的路径、反斜杠和前导斜杠写法。
        let normalized = target
            .trim_start_matches("./")
            .trim_start_matches('/')
            .replace('\\', "/");
        let candidates = [
            normalized.clone(),
            normalized.strip_prefix("笔记树/").unwrap_or(&normalized).to_string(),
        ];
        let mut target_id = None;
        for key in &candidates {
            if let Some(id) = path_to_id.get(key) {
                target_id = Some(*id);
                break;
            }
            let with_ext = format!("{key}.md");
            if let Some(id) = path_to_id.get(&with_ext) {
                target_id = Some(*id);
                break;
            }
        }
        let Some(target_id) = target_id else {
            *unresolved += 1;
            continue;
        };
        let display = if alias.trim().is_empty() {
            id_to_title
                .get(&target_id)
                .cloned()
                .unwrap_or_else(|| "未命名笔记".to_string())
        } else {
            alias
        };
        let escaped = display.replace('[', "\\[").replace(']', "\\]");
        replacements.push((start, end, format!("[{escaped}](note:{target_id})")));
    }
    if replacements.is_empty() {
        return body.to_string();
    }
    replacements.sort_by_key(|r| std::cmp::Reverse(r.0));
    let mut out = body.to_string();
    for (start, end, repl) in replacements {
        if start <= end && end <= out.len() {
            out.replace_range(start..end, &repl);
        }
    }
    out
}

fn collect_md_files(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("读取目录失败：{e}"))?;
    let mut items: Vec<_> = entries.filter_map(|e| e.ok()).collect();
    items.sort_by_key(|e| e.file_name());
    for entry in items {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let rel_path = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        if ft.is_dir() {
            collect_md_files(&path, &rel_path, out)?;
        } else if let Some(ext) = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
        {
            if ext == "md" || ext == "markdown" {
                out.push((rel_path, path));
            }
        }
    }
    Ok(())
}

fn scan_package_files(dir: &Path) -> Result<Vec<ScannedFile>, String> {
    let mut files = Vec::new();
    collect_md_files(dir, "", &mut files)?;
    let mut out = Vec::new();
    for (path, full) in files {
        let bytes = std::fs::read(&full).map_err(|e| format!("读取 {} 失败：{e}", path))?;
        let raw = String::from_utf8_lossy(&bytes)
            .trim_start_matches('\u{feff}')
            .to_string();
        let hash = sha256_hex(&bytes);
        let (meta, body) = parse_frontmatter_meta(&raw);
        out.push(ScannedFile {
            path,
            hash,
            body,
            meta,
        });
    }
    Ok(out)
}

fn normalize_path(path: &str) -> String {
    let path = path.trim_start_matches('/');
    path.strip_suffix(".markdown")
        .or_else(|| path.strip_suffix(".md"))
        .unwrap_or(path)
        .to_string()
}

type BoardColumnsSnap = Vec<(String, String, i64)>;
type BoardCardsSnap = Vec<(String, String, String, i64)>;
type BoardSnap = (String, BoardColumnsSnap, BoardCardsSnap);

fn board_snapshot_current(
    conn: &Connection,
    board_id: i64,
    allowed_note_uids: Option<&HashSet<String>>,
) -> Result<BoardSnap, String> {
    let board = db::list_boards(conn)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|b| b.id == board_id)
        .ok_or_else(|| "看板不存在".to_string())?;
    let data = db::board_data(conn, board_id).map_err(|e| e.to_string())?;
    let notes = db::list_notes_for_export(conn).map_err(|e| e.to_string())?;
    let id_to_uid: HashMap<i64, String> = notes.into_iter().map(|n| (n.id, n.uid)).collect();
    let columns = data
        .columns
        .iter()
        .enumerate()
        .map(|(i, c)| (c.uid.clone(), c.name.clone(), i as i64))
        .collect();
    let mut cards = Vec::new();
    for column in &data.columns {
        let mut position = 0i64;
        for card in data.cards.iter().filter(|c| c.column_id == column.id) {
            let note_uid = id_to_uid.get(&card.note_id).cloned().unwrap_or_default();
            if allowed_note_uids
                .map(|allowed| !allowed.contains(&note_uid))
                .unwrap_or(false)
            {
                continue;
            }
            cards.push((
                card.uid.clone(),
                column.uid.clone(),
                note_uid,
                position,
            ));
            position += 1;
        }
    }
    Ok((board.name, columns, cards))
}

fn board_snapshot_manifest(board: &ManifestBoard) -> BoardSnap {
    let columns = board
        .columns
        .iter()
        .map(|c| (c.uid.clone(), c.name.clone(), c.position))
        .collect();
    let mut cards = Vec::new();
    for column in &board.columns {
        for card in &column.cards {
            cards.push((
                card.uid.clone(),
                column.uid.clone(),
                card.note_uid.clone(),
                card.position,
            ));
        }
    }
    (board.name.clone(), columns, cards)
}

struct Analysis {
    manifest: Manifest,
    notes: Vec<ImportNotePreview>,
    boards: Vec<ImportBoardPreview>,
    external_files: Vec<ScannedFile>,
    file_by_uid: HashMap<String, ScannedFile>,
    warnings: Vec<String>,
    db_board_uids: HashMap<String, i64>,
    summary: ImportSummary,
}

fn analyze_package(conn: &Connection, dir: &Path) -> Result<Analysis, String> {
    if !dir.is_dir() {
        return Err("导入目录不存在".into());
    }
    let manifest_path = dir.join("notable-export.json");
    let raw = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("读取 notable-export.json 失败：{e}"))?;
    let manifest: Manifest = serde_json::from_str(&raw)
        .map_err(|e| format!("notable-export.json 格式错误：{e}"))?;
    if manifest.format_version != FORMAT_VERSION {
        return Err(format!("不支持的导出包版本：{}", manifest.format_version));
    }
    let mut file_by_uid = HashMap::new();
    let mut external_files = Vec::new();
    let mut warnings = Vec::new();
    let manifest_paths: HashMap<String, String> = manifest
        .notes
        .iter()
        .map(|n| (n.uid.clone(), n.path.clone()))
        .collect();
    let scanned = scan_package_files(dir)?;
    for file in scanned {
        if let Some(uid) = file.meta.uid.clone() {
            if manifest_paths.contains_key(&uid) {
                let expected = manifest_paths.get(&uid);
                match file_by_uid.entry(uid) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert(file);
                    }
                    std::collections::hash_map::Entry::Occupied(mut entry) => {
                        if expected == Some(&file.path) {
                            entry.insert(file);
                        } else if expected != Some(&entry.get().path) {
                            warnings.push(format!(
                                "发现重复 notable_id 的文件，已忽略：{}",
                                file.path
                            ));
                        }
                    }
                }
                continue;
            }
        }
        external_files.push(file);
    }

    let current_notes = db::list_notes_for_export(conn).map_err(|e| e.to_string())?;
    let hidden_for_export = if manifest.excluded_private {
        Some(db::hidden_note_ids(conn).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let mut current_by_uid = HashMap::new();
    let mut current_by_id = HashMap::new();
    for note in &current_notes {
        current_by_uid.insert(note.uid.clone(), note.clone());
        current_by_id.insert(note.id, note.clone());
    }
    let manifest_path_by_uid: HashMap<String, String> = manifest
        .notes
        .iter()
        .map(|n| (n.uid.clone(), n.path.clone()))
        .collect();
    let current_id_to_path: HashMap<i64, String> = current_by_id
        .iter()
        .filter_map(|(id, n)| manifest_path_by_uid.get(&n.uid).map(|p| (*id, p.clone())))
        .collect();
    let current_id_to_uid: HashMap<i64, String> = current_by_id
        .iter()
        .map(|(id, n)| (*id, n.uid.clone()))
        .collect();
    let current_id_to_title: HashMap<i64, String> = current_by_id
        .iter()
        .map(|(id, n)| (*id, n.title.clone()))
        .collect();
    let boards = db::list_boards(conn).map_err(|e| e.to_string())?;
    let db_board_uids: HashMap<String, i64> = boards.iter().map(|b| (b.uid.clone(), b.id)).collect();

    let mut notes = Vec::new();
    let mut summary = ImportSummary {
        new_notes: 0,
        updated_notes: 0,
        kept_db: 0,
        conflicts: 0,
        missing_files: 0,
        unchanged: 0,
        external_files: external_files.len(),
        new_boards: 0,
        changed_boards: 0,
        unresolved_links: 0,
    };
    for mnote in &manifest.notes {
        let file = file_by_uid.get(&mnote.uid);
        let db_note = current_by_uid.get(&mnote.uid);
        let (db_changed, file_changed, metadata_changed) = match db_note {
            Some(current) => {
                let mut ignored_links = Vec::new();
                let canonical_current = transform_links_to_wikilinks(
                    &current.content,
                    &current_id_to_path,
                    &current_id_to_uid,
                    &current_id_to_title,
                    hidden_for_export.as_ref(),
                    &mut ignored_links,
                );
                let current_source_hash = sha256_hex(canonical_current.as_bytes());
                let current_parent_uid = current
                    .parent_id
                    .and_then(|pid| current_by_id.get(&pid))
                    .filter(|p| {
                        !p.board_only
                            && !hidden_for_export
                                .as_ref()
                                .map(|hidden| hidden.contains(&p.id))
                                .unwrap_or(false)
                    })
                    .map(|p| p.uid.clone());
                let mnote_visibility =
                    db::normalize_ai_visibility(&mnote.ai_visibility).to_string();
                let db_changed = current_source_hash != mnote.source_hash
                    || current.title != mnote.title
                    || current.board_only != mnote.board_only
                    || db::normalize_ai_visibility(&current.ai_visibility) != mnote_visibility
                    || current_parent_uid != mnote.parent_uid;
                let (file_changed, metadata_changed) = match file {
                    Some(f) => {
                        let changed = f.hash != mnote.export_hash;
                        let file_parent_uid = if f.meta.parent_present {
                            f.meta.parent_uid.clone()
                        } else {
                            mnote.parent_uid.clone()
                        };
                        let meta_changed = f.meta.title.as_deref().unwrap_or(&mnote.title) != mnote.title
                            || file_parent_uid != mnote.parent_uid
                            || f.meta
                                .ai_visibility
                                .clone()
                                .unwrap_or_else(|| mnote_visibility.clone())
                                != mnote_visibility
                            || f.meta.board_only.unwrap_or(mnote.board_only) != mnote.board_only;
                        (changed, meta_changed)
                    }
                    None => (false, false),
                };
                (db_changed, file_changed, metadata_changed)
            }
            None => (false, file.is_some(), false),
        };
        let action = if file.is_none() {
            "missing"
        } else if db_note.is_none() {
            "new"
        } else if !file_changed && !db_changed {
            "unchanged"
        } else if !file_changed && db_changed {
            "keep_db"
        } else if file_changed && !db_changed && !metadata_changed {
            "update"
        } else {
            "conflict"
        };
        let reason = if action == "missing" {
            "导出包中缺少该笔记文件".to_string()
        } else if action == "conflict" {
            if metadata_changed {
                "笔记元数据与导出包基线不一致，且数据库或文件已变化".to_string()
            } else {
                "数据库与文件都与导出包基线不同".to_string()
            }
        } else {
            String::new()
        };
        match action {
            "new" => summary.new_notes += 1,
            "update" => summary.updated_notes += 1,
            "keep_db" => summary.kept_db += 1,
            "conflict" => summary.conflicts += 1,
            "missing" => summary.missing_files += 1,
            "unchanged" => summary.unchanged += 1,
            _ => {}
        }
        notes.push(ImportNotePreview {
            uid: mnote.uid.clone(),
            title: file
                .and_then(|f| f.meta.title.clone())
                .unwrap_or_else(|| mnote.title.clone()),
            action: action.to_string(),
            path: file.map(|f| f.path.clone()).unwrap_or_else(|| mnote.path.clone()),
            reason,
            db_changed,
            file_changed,
        });
    }

    let manifest_note_uids: HashSet<String> =
        manifest.notes.iter().map(|n| n.uid.clone()).collect();
    let allowed_board_notes = if manifest.excluded_private {
        Some(&manifest_note_uids)
    } else {
        None
    };
    let mut board_previews = Vec::new();
    for board in &manifest.boards {
        let action = if let Some(&board_id) = db_board_uids.get(&board.uid) {
            let current = board_snapshot_current(conn, board_id, allowed_board_notes)?;
            let expected = board_snapshot_manifest(board);
            if current == expected {
                "unchanged"
            } else {
                summary.changed_boards += 1;
                "conflict"
            }
        } else {
            summary.new_boards += 1;
            "create"
        };
        board_previews.push(ImportBoardPreview {
            uid: board.uid.clone(),
            name: board.name.clone(),
            action: action.to_string(),
            reason: if action == "conflict" {
                "目标库中的看板结构已与导出包不同".to_string()
            } else if action == "create" {
                "目标库中没有该看板".to_string()
            } else {
                String::new()
            },
        });
    }

    // 粗略统计新文件/更新文件里的未解析 wikilink，供预览提示。
    let mut path_to_manifest = HashMap::new();
    for mnote in &manifest.notes {
        path_to_manifest.insert(normalize_path(&mnote.path), mnote.uid.clone());
    }
    for f in file_by_uid.values() {
        for (start, _end, target, _alias) in scan_wikilink_paths(&f.body) {
            let _ = start;
            let norm = normalize_path(&target);
            if !path_to_manifest.contains_key(&norm)
                && !file_by_uid.values().any(|other| normalize_path(&other.path) == norm)
            {
                summary.unresolved_links += 1;
            }
        }
    }

    Ok(Analysis {
        manifest,
        notes,
        boards: board_previews,
        external_files,
        file_by_uid,
        warnings,
        db_board_uids,
        summary,
    })
}

fn prune_empty_dirs(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            prune_empty_dirs(&path);
            if std::fs::read_dir(&path)
                .map(|mut it| it.next().is_none())
                .unwrap_or(false)
            {
                let _ = std::fs::remove_dir(&path);
            }
        }
    }
}

fn remove_stale_package_md(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            remove_stale_package_md(&path);
            if std::fs::read_dir(&path)
                .map(|mut it| it.next().is_none())
                .unwrap_or(false)
            {
                let _ = std::fs::remove_dir(&path);
            }
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
            .unwrap_or(false)
        {
            if let Ok(raw) = std::fs::read_to_string(&path) {
                let (meta, _) = parse_frontmatter_meta(&raw);
                if meta.uid.is_some() {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
}

fn cleanup_previous_package(destination: &Path) {
    let manifest_path = destination.join("notable-export.json");
    if let Ok(raw) = std::fs::read_to_string(&manifest_path) {
        if let Ok(manifest) = serde_json::from_str::<Manifest>(&raw) {
            if manifest.format_version == FORMAT_VERSION {
                for note in &manifest.notes {
                    let rel = Path::new(&note.path);
                    if rel.is_absolute()
                        || rel
                            .components()
                            .any(|c| !matches!(c, std::path::Component::Normal(_)))
                    {
                        continue;
                    }
                    let full = destination.join(rel);
                    if full.is_file() {
                        let _ = std::fs::remove_file(&full);
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_file(&manifest_path);
    let _ = std::fs::remove_file(destination.join("notable-export.json.tmp"));
    for sub in ["笔记树", "看板"] {
        let dir = destination.join(sub);
        if dir.is_dir() {
            remove_stale_package_md(&dir);
            prune_empty_dirs(&dir);
            if let Ok(mut it) = std::fs::read_dir(&dir) {
                if it.next().is_none() {
                    let _ = std::fs::remove_dir(&dir);
                }
            }
        }
    }
}

pub struct ExportBundle {
    notes: Vec<db::ExportNote>,
    boards: Vec<(db::Board, db::BoardData)>,
    exclude_private: bool,
    hidden_ids: HashSet<i64>,
}

pub fn collect_export_bundle(
    conn: &Connection,
    exclude_private: bool,
) -> Result<ExportBundle, String> {
    let notes = db::list_notes_for_export(conn).map_err(|e| e.to_string())?;
    let hidden_ids = if exclude_private {
        db::hidden_note_ids(conn).map_err(|e| e.to_string())?
    } else {
        HashSet::new()
    };
    let notes = if exclude_private {
        notes
            .into_iter()
            .filter(|n| !hidden_ids.contains(&n.id))
            .collect()
    } else {
        notes
    };
    let boards = db::list_boards(conn).map_err(|e| e.to_string())?;
    let mut board_data = Vec::with_capacity(boards.len());
    for board in boards {
        let data = db::board_data(conn, board.id).map_err(|e| e.to_string())?;
        board_data.push((board, data));
    }
    Ok(ExportBundle {
        notes,
        boards: board_data,
        exclude_private,
        hidden_ids,
    })
}

#[cfg(test)]
pub fn export_package(
    conn: &Connection,
    destination: &Path,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<ExportResult, String> {
    let bundle = collect_export_bundle(conn, false)?;
    export_bundle(&bundle, destination, progress)
}

pub fn export_bundle(
    bundle: &ExportBundle,
    destination: &Path,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<ExportResult, String> {
    if !destination.is_dir() {
        return Err("导出目录不存在".into());
    }
    let now = db::now_ms();
    let mut notes_by_id: HashMap<i64, db::ExportNote> = HashMap::new();
    for note in &bundle.notes {
        notes_by_id.insert(note.id, note.clone());
    }
    let id_to_uid: HashMap<i64, String> = notes_by_id
        .iter()
        .map(|(id, n)| (*id, n.uid.clone()))
        .collect();
    let id_to_title: HashMap<i64, String> = notes_by_id
        .iter()
        .map(|(id, n)| (*id, n.title.clone()))
        .collect();

    cleanup_previous_package(destination);
    let notes_dir = destination.join("笔记树");
    let boards_dir = destination.join("看板");
    std::fs::create_dir_all(&notes_dir).map_err(|e| e.to_string())?;
    let mut rel_path_by_id: HashMap<i64, String> = HashMap::new();
    let mut board_info: HashMap<i64, (String, String)> = HashMap::new();

    fn plan_tree(
        destination: &Path,
        rel_dir: &str,
        parent: Option<i64>,
        notes: &HashMap<i64, db::ExportNote>,
        children: &HashMap<Option<i64>, Vec<i64>>,
        rel_path_by_id: &mut HashMap<i64, String>,
    ) -> Result<(), String> {
        let Some(ids) = children.get(&parent) else {
            return Ok(());
        };
        let dir = if rel_dir.is_empty() {
            destination.to_path_buf()
        } else {
            destination.join(rel_dir)
        };
        let mut used = HashSet::new();
        for &id in ids {
            let Some(note) = notes.get(&id) else { continue };
            let base = unique_export_base(&dir, &note.title, "未命名笔记", &mut used);
            let rel = if rel_dir.is_empty() {
                format!("{base}.md")
            } else {
                format!("{rel_dir}/{base}.md")
            };
            rel_path_by_id.insert(id, rel);
            if children
                .get(&Some(id))
                .map(|v| !v.is_empty())
                .unwrap_or(false)
            {
                let child_rel = if rel_dir.is_empty() {
                    base.clone()
                } else {
                    format!("{rel_dir}/{base}")
                };
                plan_tree(
                    destination,
                    &child_rel,
                    Some(id),
                    notes,
                    children,
                    rel_path_by_id,
                )?;
            }
        }
        Ok(())
    }

    let mut children: HashMap<Option<i64>, Vec<i64>> = HashMap::new();
    for (id, note) in &notes_by_id {
        if note.board_only {
            continue;
        }
        let parent = match note.parent_id {
            Some(pid)
                if pid != *id
                    && notes_by_id
                        .get(&pid)
                        .map(|p| !p.board_only)
                        .unwrap_or(false) =>
            {
                Some(pid)
            }
            _ => None,
        };
        children.entry(parent).or_default().push(*id);
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| {
            let ta = notes_by_id.get(a).map(|n| n.title.as_str()).unwrap_or("");
            let tb = notes_by_id.get(b).map(|n| n.title.as_str()).unwrap_or("");
            ta.cmp(tb).then_with(|| a.cmp(b))
        });
    }
    plan_tree(
        destination,
        "笔记树",
        None,
        &notes_by_id,
        &children,
        &mut rel_path_by_id,
    )?;

    let mut manifest_boards = Vec::new();
    let mut board_count = 0usize;
    if !bundle.boards.is_empty() {
        std::fs::create_dir_all(&boards_dir).map_err(|e| e.to_string())?;
        let mut board_used = HashSet::new();
        for (board_index, (board, data)) in bundle.boards.iter().enumerate() {
            let board_base = unique_export_base(&boards_dir, &board.name, "未命名看板", &mut board_used);
            let board_rel = format!("看板/{board_base}");
            let board_dir = destination.join(&board_rel);
            let mut mcolumns = Vec::new();
            let mut column_used = HashSet::new();
            for (col_index, column) in data.columns.iter().enumerate() {
                let col_base = unique_export_base(
                    &board_dir,
                    &column.name,
                    "未命名列",
                    &mut column_used,
                );
                let col_rel = format!("{board_rel}/{col_base}");
                let col_dir = destination.join(&col_rel);
                let mut card_used = HashSet::new();
                let mut mcards = Vec::new();
                let mut card_position = 0i64;
                for card in data.cards.iter().filter(|c| c.column_id == column.id) {
                    let Some(note) = notes_by_id.get(&card.note_id) else {
                        continue;
                    };
                    board_count += 1;
                    mcards.push(ManifestCard {
                        uid: card.uid.clone(),
                        note_uid: note.uid.clone(),
                        position: card_position,
                    });
                    card_position += 1;
                    if note.board_only && !rel_path_by_id.contains_key(&note.id) {
                        let base = unique_export_base(
                            &col_dir,
                            &note.title,
                            "未命名笔记",
                            &mut card_used,
                        );
                        rel_path_by_id.insert(note.id, format!("{col_rel}/{base}.md"));
                        board_info.insert(note.id, (board.uid.clone(), column.uid.clone()));
                    }
                }
                mcolumns.push(ManifestColumn {
                    uid: column.uid.clone(),
                    name: column.name.clone(),
                    position: col_index as i64,
                    cards: mcards,
                });
            }
            manifest_boards.push(ManifestBoard {
                uid: board.uid.clone(),
                name: board.name.clone(),
                position: board_index as i64,
                columns: mcolumns,
            });
        }
    }
    // 兜底：仍未被路径覆盖的看板专属笔记放在 看板/未归档。
    let mut fallback_used = HashSet::new();
    let fallback_rel = "看板/未归档";
    let fallback_dir = destination.join(fallback_rel);
    for note in notes_by_id.values() {
        if rel_path_by_id.contains_key(&note.id) {
            continue;
        }
        let base = unique_export_base(
            &fallback_dir,
            &note.title,
            "未命名笔记",
            &mut fallback_used,
        );
        rel_path_by_id.insert(note.id, format!("{fallback_rel}/{base}.md"));
    }

    let id_to_path: HashMap<i64, String> = rel_path_by_id.clone();
    let _ = std::fs::remove_file(destination.join("notable-export.json"));

    let total = notes_by_id.len();
    let mut done = 0usize;
    progress(0, total);
    let mut manifest_notes = Vec::new();
    let mut ids: Vec<i64> = notes_by_id.keys().copied().collect();
    ids.sort_unstable();
    let tree_count = notes_by_id.values().filter(|n| !n.board_only).count();
    for id in ids {
        let Some(note) = notes_by_id.get(&id) else { continue };
        let Some(rel_path) = id_to_path.get(&id) else { continue };
        let full_path = destination.join(rel_path);
        if let Some(parent) = full_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut converted_links = Vec::new();
        let linked = transform_links_to_wikilinks(
            &note.content,
            &id_to_path,
            &id_to_uid,
            &id_to_title,
            if bundle.exclude_private {
                Some(&bundle.hidden_ids)
            } else {
                None
            },
            &mut converted_links,
        );
        let parent_uid = note
            .parent_id
            .and_then(|pid| notes_by_id.get(&pid))
            .filter(|p| !p.board_only)
            .map(|p| p.uid.clone());
        let (board_uid, column_uid) = board_info
            .get(&id)
            .cloned()
            .map(|(b, c)| (Some(b), Some(c)))
            .unwrap_or((None, None));
        let meta = NotableMeta {
            uid: Some(note.uid.clone()),
            title: Some(note.title.clone()),
            parent_uid: parent_uid.clone(),
            parent_present: true,
            board_only: Some(note.board_only),
            ai_visibility: Some(note.ai_visibility.clone()),
            board_uid,
            column_uid,
        };
        let file_text = build_export_file(&linked, &meta);
        std::fs::write(&full_path, file_text.as_bytes())
            .map_err(|e| format!("写入 {} 失败：{e}", note.title))?;
        manifest_notes.push(ManifestNote {
            uid: note.uid.clone(),
            title: note.title.clone(),
            parent_uid,
            board_only: note.board_only,
            ai_visibility: db::normalize_ai_visibility(&note.ai_visibility).to_string(),
            path: rel_path.clone(),
            source_hash: sha256_hex(linked.as_bytes()),
            export_hash: sha256_hex(file_text.as_bytes()),
            links: converted_links,
        });
        done += 1;
        progress(done, total);
    }
    manifest_notes.sort_by(|a, b| a.path.cmp(&b.path));

    let manifest = Manifest {
        format_version: FORMAT_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        exported_at: now,
        excluded_private: bundle.exclude_private,
        notes: manifest_notes,
        boards: manifest_boards,
    };
    let manifest_json =
        serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    let tmp_path = destination.join("notable-export.json.tmp");
    let final_path = destination.join("notable-export.json");
    std::fs::write(&tmp_path, manifest_json.as_bytes()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp_path, &final_path).map_err(|e| e.to_string())?;

    Ok(ExportResult {
        count: total,
        tree_count,
        board_count,
        directory: destination.to_string_lossy().to_string(),
    })
}

pub fn preview_import(conn: &Connection, dir: &Path) -> Result<ImportPreview, String> {
    let analysis = analyze_package(conn, dir)?;
    Ok(ImportPreview {
        format_version: analysis.manifest.format_version,
        exported_at: analysis.manifest.exported_at,
        notes: analysis.notes,
        boards: analysis.boards,
        new_files: analysis
            .external_files
            .iter()
            .map(|f| f.path.clone())
            .collect(),
        warnings: analysis.warnings,
        summary: analysis.summary,
    })
}

pub fn apply_import(
    conn: &Connection,
    dir: &Path,
    resolutions: &HashMap<String, String>,
) -> Result<ImportResult, String> {
    let analysis = analyze_package(conn, dir)?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let now = db::now_ms();
    let mut uid_to_id: HashMap<String, i64> = HashMap::new();
    let mut id_to_title: HashMap<i64, String> = HashMap::new();
    // 目标库所有笔记（含回收站）的 uid 占用情况，避免插入重复 uid。
    let mut all_uids: HashSet<String> = HashSet::new();
    {
        let mut stmt = tx
            .prepare("SELECT uid FROM notes")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        for row in rows {
            all_uids.insert(row.map_err(|e| e.to_string())?);
        }
    }
    let mut existing_note_ids: HashMap<String, i64> = HashMap::new();
    {
        let mut stmt = tx
            .prepare("SELECT id, uid FROM notes WHERE deleted_at IS NULL")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (id, uid) = row.map_err(|e| e.to_string())?;
            existing_note_ids.insert(uid, id);
        }
    }
    let note_preview_by_uid: HashMap<&str, &ImportNotePreview> = analysis
        .notes
        .iter()
        .map(|n| (n.uid.as_str(), n))
        .collect();
    let mut new_count = 0usize;
    let mut updated_count = 0usize;
    let mut copied_count = 0usize;
    let mut warnings = analysis.warnings.clone();
    let mut unresolved = 0usize;

    // 先为所有需要新建的笔记及其他包内笔记分配目标库内部 id。
    for mnote in &analysis.manifest.notes {
        if let Some(&id) = existing_note_ids.get(&mnote.uid) {
            uid_to_id.insert(mnote.uid.clone(), id);
            continue;
        }
        let preview = note_preview_by_uid.get(mnote.uid.as_str()).copied();
        let Some(preview) = preview else { continue };
        if preview.action != "new" {
            continue;
        }
        let mut uid = mnote.uid.clone();
        if all_uids.contains(&uid) {
            // 回收站里的旧笔记占用了这个 UID：给它换新 UID，把原 UID 留给当前活跃笔记。
            let trashed_ids: Vec<i64> = {
                let mut stmt = tx
                    .prepare("SELECT id FROM notes WHERE deleted_at IS NOT NULL AND uid=?1")
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![uid], |r| r.get::<_, i64>(0))
                    .map_err(|e| e.to_string())?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(|e| e.to_string())?
            };
            for trashed_id in trashed_ids {
                let fresh = db::new_uid(&tx).map_err(|e| e.to_string())?;
                tx.execute(
                    "UPDATE notes SET uid=?1 WHERE id=?2",
                    params![fresh, trashed_id],
                )
                .map_err(|e| e.to_string())?;
                all_uids.insert(fresh);
            }
            all_uids.remove(&mnote.uid);
            if all_uids.contains(&mnote.uid) {
                uid = db::new_uid(&tx).map_err(|e| e.to_string())?;
            }
        }
        all_uids.insert(uid.clone());
        tx.execute(
            "INSERT INTO notes(parent_id,title,content,created_at,updated_at,board_only,ai_visibility,uid) VALUES(NULL,'','',?1,?1,0,'inherit',?2)",
            params![now, uid],
        )
        .map_err(|e| e.to_string())?;
        let id = tx.last_insert_rowid();
        uid_to_id.insert(mnote.uid.clone(), id);
    }
    // 外部新增文件分配 id。
    let mut external_ids: Vec<(ScannedFile, String, i64)> = Vec::new();
    for file in &analysis.external_files {
        let mut uid = file.meta.uid.clone().filter(|u| !u.is_empty() && !all_uids.contains(u));
        if uid.is_none() {
            uid = Some(db::new_uid(&tx).map_err(|e| e.to_string())?);
        }
        let uid = uid.unwrap();
        all_uids.insert(uid.clone());
        tx.execute(
            "INSERT INTO notes(parent_id,title,content,created_at,updated_at,board_only,ai_visibility,uid) VALUES(NULL,'','',?1,?1,0,'inherit',?2)",
            params![now, uid],
        )
        .map_err(|e| e.to_string())?;
        let id = tx.last_insert_rowid();
        external_ids.push((file.clone(), uid, id));
    }
    // 冲突选择“两者都留”直接建副本占位。
    let mut copy_ids: HashMap<String, i64> = HashMap::new();
    for mnote in &analysis.manifest.notes {
        let Some(preview) = note_preview_by_uid.get(mnote.uid.as_str()).copied() else {
            continue;
        };
        if preview.action == "conflict"
            && resolutions.get(&mnote.uid).map(|s| s.as_str()) == Some("both")
        {
            let uid = db::new_uid(&tx).map_err(|e| e.to_string())?;
            all_uids.insert(uid.clone());
            tx.execute(
                "INSERT INTO notes(parent_id,title,content,created_at,updated_at,board_only,ai_visibility,uid) VALUES(NULL,'','',?1,?1,0,'inherit',?2)",
                params![now, uid],
            )
            .map_err(|e| e.to_string())?;
            copy_ids.insert(mnote.uid.clone(), tx.last_insert_rowid());
        }
    }

    // 路径 -> 目标内部 id，供 wikilink 还原使用。
    let mut path_to_id: HashMap<String, i64> = HashMap::new();
    for mnote in &analysis.manifest.notes {
        if let Some(&id) = uid_to_id.get(&mnote.uid) {
            path_to_id.insert(normalize_path(&mnote.path), id);
        }
    }
    for mnote in &analysis.manifest.notes {
        if let Some(&id) = uid_to_id.get(&mnote.uid) {
            if let Some(file) = analysis.file_by_uid.get(&mnote.uid) {
                path_to_id.insert(normalize_path(&file.path), id);
            }
        }
    }
    for (file, _uid, id) in &external_ids {
        path_to_id.insert(normalize_path(&file.path), *id);
    }
    // 预填标题映射。
    for mnote in &analysis.manifest.notes {
        if let Some(&id) = uid_to_id.get(&mnote.uid) {
            id_to_title.insert(id, mnote.title.clone());
        }
    }
    for (file, _uid, id) in &external_ids {
        id_to_title.insert(*id, file.meta.title.clone().unwrap_or_else(|| "未命名笔记".to_string()));
    }

    // 解析父级 uid -> 目标 id。
    // 应用笔记新建/更新。
    for mnote in &analysis.manifest.notes {
        let Some(preview) = note_preview_by_uid.get(mnote.uid.as_str()).copied() else {
            continue;
        };
        let file = analysis.file_by_uid.get(&mnote.uid).cloned();
        let choice = resolutions
            .get(&mnote.uid)
            .map(|s| s.as_str())
            .unwrap_or("db");
        let existing_id = existing_note_ids.get(&mnote.uid).copied();
        let mut target_title = mnote.title.clone();
        let mut target_parent_uid = mnote.parent_uid.clone();
        let mut target_visibility =
            db::normalize_ai_visibility(&mnote.ai_visibility).to_string();
        let mut target_board_only = mnote.board_only;
        let should_create = preview.action == "new";
        let should_update = preview.action == "update"
            || (preview.action == "conflict" && choice == "file");
        let should_copy = preview.action == "conflict" && choice == "both";
        if !should_create && !should_update && !should_copy {
            continue;
        }
        let Some(file) = file else { continue };
        if should_create || should_update || should_copy {
            target_title = file
                .meta
                .title
                .clone()
                .unwrap_or_else(|| mnote.title.clone());
            target_parent_uid = if file.meta.parent_present {
                file.meta.parent_uid.clone()
            } else {
                mnote.parent_uid.clone()
            };
            target_visibility = file.meta.ai_visibility.clone().unwrap_or_else(|| {
                db::normalize_ai_visibility(&mnote.ai_visibility).to_string()
            });
            if file.meta.board_only.is_some() {
                target_board_only = file.meta.board_only.unwrap_or(mnote.board_only);
            }
        }
        let parent_id = {
            let uid = target_parent_uid.as_deref();
            uid.and_then(|u| uid_to_id.get(u).copied())
        };
        let content = convert_wikilinks_to_note_links(
            &file.body,
            &path_to_id,
            &id_to_title,
            &mut unresolved,
        );
        if should_create {
            let Some(&id) = uid_to_id.get(&mnote.uid) else { continue };
            tx.execute(
                "UPDATE notes SET title=?2, content=?3, parent_id=?4, board_only=?5, ai_visibility=?6, updated_at=?7 WHERE id=?1",
                params![
                    id,
                    target_title,
                    content,
                    parent_id,
                    if target_board_only { 1 } else { 0 },
                    target_visibility,
                    now
                ],
            )
            .map_err(|e| e.to_string())?;
            db::sync_links(&tx, id, &content).map_err(|e| e.to_string())?;
            id_to_title.insert(id, target_title);
            new_count += 1;
        } else if should_update {
            let Some(id) = existing_id else { continue };
            tx.execute(
                "UPDATE notes SET title=?2, content=?3, parent_id=?4, board_only=?5, ai_visibility=?6, updated_at=?7 WHERE id=?1",
                params![
                    id,
                    target_title,
                    content,
                    parent_id,
                    if target_board_only { 1 } else { 0 },
                    target_visibility,
                    now
                ],
            )
            .map_err(|e| e.to_string())?;
            db::sync_links(&tx, id, &content).map_err(|e| e.to_string())?;
            id_to_title.insert(id, target_title);
            updated_count += 1;
        } else if should_copy {
            let Some(&id) = copy_ids.get(&mnote.uid) else { continue };
            tx.execute(
                "UPDATE notes SET title=?2, content=?3, parent_id=?4, board_only=0, ai_visibility=?5, updated_at=?6 WHERE id=?1",
                params![
                    id,
                    target_title,
                    content,
                    parent_id,
                    target_visibility,
                    now
                ],
            )
            .map_err(|e| e.to_string())?;
            db::sync_links(&tx, id, &content).map_err(|e| e.to_string())?;
            id_to_title.insert(id, target_title);
            copied_count += 1;
        }
    }

    // 应用外部新增文件。
    for (file, _uid, id) in &external_ids {
        let parent_id = {
            // 根据目录层级查找最近的祖先笔记文件路径。
            let rel = normalize_path(&file.path);
            let mut parent = None;
            let mut cur = rel.as_str();
            while let Some(pos) = cur.rfind('/') {
                cur = &cur[..pos];
                if let Some(pid) = path_to_id.get(cur) {
                    if *pid != *id {
                        parent = Some(*pid);
                        break;
                    }
                }
            }
            parent
        };
        let title = file
            .meta
            .title
            .clone()
            .or_else(|| {
                Path::new(&file.path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_string())
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "未命名笔记".to_string());
        let content = convert_wikilinks_to_note_links(
            &file.body,
            &path_to_id,
            &id_to_title,
            &mut unresolved,
        );
        tx.execute(
            "UPDATE notes SET title=?2, content=?3, parent_id=?4, ai_visibility=?5, updated_at=?6 WHERE id=?1",
            params![
                id,
                title,
                content,
                parent_id,
                file.meta
                    .ai_visibility
                    .clone()
                    .unwrap_or_else(|| "inherit".to_string()),
                now
            ],
        )
        .map_err(|e| e.to_string())?;
        db::sync_links(&tx, *id, &content).map_err(|e| e.to_string())?;
        id_to_title.insert(*id, title);
        new_count += 1;
    }

    // 应用看板创建或包结构覆盖。
    let mut created_boards = 0usize;
    let mut updated_boards = 0usize;
    for board in &analysis.manifest.boards {
        let preview = analysis.boards.iter().find(|b| b.uid == board.uid);
        let Some(preview) = preview else { continue };
        let choice = resolutions
            .get(&board.uid)
            .map(|s| s.as_str())
            .unwrap_or("db");
        let create = preview.action == "create";
        let restore = preview.action == "conflict" && choice == "package";
        if !create && !restore {
            continue;
        }
        let board_id = if create {
            tx.execute(
                "INSERT INTO boards(name, position, uid) VALUES(?1, ?2, ?3)",
                params![board.name, board.position, board.uid],
            )
            .map_err(|e| e.to_string())?;
            created_boards += 1;
            tx.last_insert_rowid()
        } else {
            let Some(&board_id) = analysis.db_board_uids.get(&board.uid) else { continue };
            tx.execute(
                "UPDATE boards SET name=?2 WHERE id=?1",
                params![board_id, board.name],
            )
            .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM columns WHERE board_id=?1", params![board_id])
                .map_err(|e| e.to_string())?;
            updated_boards += 1;
            board_id
        };
        for column in &board.columns {
            tx.execute(
                "INSERT INTO columns(board_id, name, position, uid) VALUES(?1, ?2, ?3, ?4)",
                params![board_id, column.name, column.position, column.uid],
            )
            .map_err(|e| e.to_string())?;
            let column_id = tx.last_insert_rowid();
            for card in &column.cards {
                let Some(&note_id) = uid_to_id.get(&card.note_uid) else {
                    warnings.push(format!(
                        "看板《{}》中的卡片引用了未导入的笔记：{}",
                        board.name, card.note_uid
                    ));
                    continue;
                };
                tx.execute(
                    "INSERT INTO cards(column_id, note_id, position, uid) VALUES(?1, ?2, ?3, ?4)",
                    params![column_id, note_id, card.position, card.uid],
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }
    // 没有卡片的看板专属笔记回到普通树，避免导完后不可见。
    tx.execute(
        "UPDATE notes SET board_only=0 WHERE board_only=1 AND id NOT IN (SELECT note_id FROM cards)",
        [],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;

    Ok(ImportResult {
        created_notes: new_count,
        updated_notes: updated_count,
        copied_notes: copied_count,
        created_boards,
        updated_boards,
        unresolved_links: unresolved,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn mem() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::test_prepare(&conn).unwrap();
        conn
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "notable-package-{name}-{}-{}",
            std::process::id(),
            db::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read_manifest(dir: &Path) -> Manifest {
        serde_json::from_str(
            &std::fs::read_to_string(dir.join("notable-export.json")).unwrap(),
        )
        .unwrap()
    }

    fn all_package_files(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    out.push(path);
                }
            }
        }
        walk(dir, &mut out);
        out
    }

    #[test]
    fn scan_wikilinks_finds_path() {
        let body = "链接 [[笔记树/父笔记/子笔记|子笔记]]\n";
        let links = scan_wikilink_paths(body);
        assert_eq!(links.len(), 1, "links={:?}", links);
        assert_eq!(links[0].2, "笔记树/父笔记/子笔记");
    }

    #[test]
    fn wikilink_transform_and_restore_roundtrip() {
        let conn = mem();
        let parent = db::create_note(&conn, None, "父笔记", "父内容").unwrap();
        let child = db::create_note(&conn, Some(parent), "子笔记", "").unwrap();
        let link = format!("见 [子笔记](note:{child}) 和 `[x](note:{child})`");
        db::update_note(&conn, parent, "父笔记", &link).unwrap();
        let notes = db::list_notes_for_export(&conn).unwrap();
        let mut id_to_path = HashMap::new();
        let mut id_to_uid = HashMap::new();
        let mut id_to_title = HashMap::new();
        for n in &notes {
            id_to_path.insert(n.id, format!("笔记树/{}.md", n.title));
            id_to_uid.insert(n.id, n.uid.clone());
            id_to_title.insert(n.id, n.title.clone());
        }
        let mut links = Vec::new();
        let out = transform_links_to_wikilinks(
            &link,
            &id_to_path,
            &id_to_uid,
            &id_to_title,
            None,
            &mut links,
        );
        assert!(out.contains("[[笔记树/子笔记|子笔记]]"));
        assert!(out.contains("`[x](note:"));
        assert_eq!(links.len(), 1);
    }

    #[test]
    fn export_and_import_package_roundtrip_on_fresh_db() {
        let conn = mem();
        let parent = db::create_note(&conn, None, "父笔记", "父内容").unwrap();
        let child = db::create_note(&conn, Some(parent), "子笔记", "").unwrap();
        db::update_note(
            &conn,
            parent,
            "父笔记",
            &format!("链接 [子笔记](note:{child})"),
        )
        .unwrap();
        let board = db::list_boards(&conn).unwrap()[0].id;
        let col = db::board_data(&conn, board).unwrap().columns[0].id;
        let board_note = db::create_board_note(&conn, col).unwrap();
        db::update_note(&conn, board_note, "看板任务", "任务内容").unwrap();
        let hidden = db::create_note(&conn, None, "私密", "秘密").unwrap();
        db::set_note_ai_visibility(&conn, hidden, "private").unwrap();

        let dir = temp_dir("export");
        let mut progress = Vec::new();
        let result = export_package(&conn, &dir, &mut |done, total| {
            progress.push((done, total));
        })
        .unwrap();
        assert_eq!(result.count, 4);
        assert_eq!(progress.first(), Some(&(0, 4)));
        assert_eq!(progress.last(), Some(&(4, 4)));
        assert!(dir.join("notable-export.json").exists());
        let parent_file = std::fs::read_to_string(dir.join("笔记树/父笔记.md")).unwrap();
        assert!(parent_file.contains("notable_id:"));
        assert!(parent_file.contains("[[笔记树/父笔记/子笔记|子笔记]]"));
        assert!(!dir.join("笔记树/看板任务.md").exists());
        let hidden_file = std::fs::read_to_string(dir.join("笔记树/私密.md")).unwrap();
        assert!(hidden_file.contains("notable_ai_visibility: \"private\""));

        let fresh = mem();
        let preview = preview_import(&fresh, &dir).unwrap();
        assert_eq!(preview.summary.new_notes, 4);
        let applied = apply_import(&fresh, &dir, &HashMap::new()).unwrap();
        assert_eq!(applied.created_notes, 4);
        let notes = db::list_notes_for_export(&fresh).unwrap();
        assert_eq!(notes.len(), 4);
        let parent_new = notes.iter().find(|n| n.title == "父笔记").unwrap();
        let child_new = notes.iter().find(|n| n.title == "子笔记").unwrap();
        let parent_note = db::get_note(&fresh, parent_new.id).unwrap().unwrap();
        assert!(
            parent_note
                .content
                .contains(&format!("[子笔记](note:{})", child_new.id)),
            "content={:?}",
            parent_note.content
        );
        assert_eq!(db::backlinks(&fresh, child_new.id).unwrap().len(), 1);
        let hidden_new = notes.iter().find(|n| n.title == "私密").unwrap();
        assert_eq!(hidden_new.ai_visibility, "private");
        let boards = db::list_boards(&fresh).unwrap();
        let board_datas: Vec<_> = boards
            .iter()
            .map(|b| db::board_data(&fresh, b.id).unwrap())
            .collect();
        assert!(board_datas.iter().any(|d| d.cards.len() == 1));

        // 再次导入应识别为未变化，不重复建笔记。
        let preview2 = preview_import(&fresh, &dir).unwrap();
        assert_eq!(preview2.summary.unchanged, 4);
        let applied2 = apply_import(&fresh, &dir, &HashMap::new()).unwrap();
        assert_eq!(applied2.created_notes, 0);
        assert_eq!(db::list_notes_for_export(&fresh).unwrap().len(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_detects_both_sides_changed_and_keeps_db_by_default() {
        let conn = mem();
        let id = db::create_note(&conn, None, "笔记", "原始内容").unwrap();
        let dir = temp_dir("conflict");
        export_package(&conn, &dir, &mut |_, _| {}).unwrap();
        db::update_note(&conn, id, "笔记", "数据库改了").unwrap();
        let path = dir.join("笔记树/笔记.md");
        let text = std::fs::read_to_string(&path).unwrap().replace("原始内容", "文件改了");
        std::fs::write(&path, text).unwrap();
        let preview = preview_import(&conn, &dir).unwrap();
        assert_eq!(preview.summary.conflicts, 1);
        apply_import(&conn, &dir, &HashMap::new()).unwrap();
        assert_eq!(
            db::get_note(&conn, id).unwrap().unwrap().content,
            "数据库改了"
        );
        let mut choices = HashMap::new();
        choices.insert(
            db::list_notes_for_export(&conn).unwrap()[0].uid.clone(),
            "both".to_string(),
        );
        let res = apply_import(&conn, &dir, &choices).unwrap();
        assert_eq!(res.copied_notes, 1);
        assert_eq!(db::list_notes_for_export(&conn).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn export_preserves_user_frontmatter_literal_wikilinks_and_unresolved_links() {
        let conn = mem();
        let target = db::create_note(&conn, None, "目标", "目标内容").unwrap();
        let source = db::create_note(&conn, None, "来源", "").unwrap();
        let original = format!(
            "---\nuser_key: keep\n---\n手写 [[未收录]] 和 `[代码](note:{target})` 和 [目标](note:{target})\n"
        );
        db::update_note(&conn, source, "来源", &original).unwrap();
        let dir = temp_dir("frontmatter");
        export_package(&conn, &dir, &mut |_, _| {}).unwrap();
        let file = std::fs::read_to_string(dir.join("笔记树/来源.md")).unwrap();
        assert!(file.contains("user_key: keep"));
        assert!(file.contains("notable_id:"));
        assert!(file.contains("手写 [[未收录]]"));
        assert!(file.contains("[[笔记树/目标|目标]]"));
        assert!(file.contains("`[代码](note:"));

        let fresh = mem();
        let preview = preview_import(&fresh, &dir).unwrap();
        for n in &preview.notes {
            if n.title == "来源" {
                assert_eq!(n.action, "new");
            }
        }
        let result = apply_import(&fresh, &dir, &HashMap::new()).unwrap();
        assert_eq!(result.created_notes, 2);
        assert!(result.unresolved_links >= 1);
        let notes = db::list_notes_for_export(&fresh).unwrap();
        let src = notes.iter().find(|n| n.title == "来源").unwrap();
        let target_new = notes.iter().find(|n| n.title == "目标").unwrap();
        let content = db::get_note(&fresh, src.id).unwrap().unwrap().content;
        assert!(content.starts_with("---\nuser_key: keep\n---\n"));
        assert!(content.contains("手写 [[未收录]]"));
        assert!(content.contains(&format!("[目标](note:{})", target_new.id)));
        assert!(content.contains(&format!("`[代码](note:{target})`")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_can_exclude_private_and_preserves_visibility_exceptions() {
        let conn = mem();
        let visible = db::create_note(&conn, None, "公开", "").unwrap();
        let private_root = db::create_note(&conn, None, "私密区", "秘密正文").unwrap();
        let inherited = db::create_note(&conn, Some(private_root), "继承隐藏", "继承秘密").unwrap();
        let allowed = db::create_note(&conn, Some(private_root), "例外可见", "可导出").unwrap();
        let denied = db::create_note(&conn, None, "单笔记隐藏", "不可导出").unwrap();
        db::set_note_ai_visibility(&conn, private_root, "private").unwrap();
        db::set_note_ai_visibility(&conn, allowed, "allow").unwrap();
        db::set_note_ai_visibility(&conn, denied, "deny").unwrap();
        db::update_note(
            &conn,
            visible,
            "公开",
            &format!(
                "链接 [私密](note:{private_root}) [继承](note:{inherited}) [例外](note:{allowed})"
            ),
        )
        .unwrap();
        let board = db::list_boards(&conn).unwrap()[0].id;
        let col = db::board_data(&conn, board).unwrap().columns[0].id;
        db::create_card(&conn, col, visible).unwrap();
        db::create_card(&conn, col, denied).unwrap();
        db::create_card(&conn, col, allowed).unwrap();

        let dir = temp_dir("exclude-private");
        let bundle = collect_export_bundle(&conn, true).unwrap();
        let result = export_bundle(&bundle, &dir, &mut |_, _| {}).unwrap();
        assert_eq!(result.count, 2);
        assert!(!dir.join("笔记树/私密区.md").exists());
        assert!(!dir.join("笔记树/单笔记隐藏.md").exists());
        let visible_file = std::fs::read_to_string(dir.join("笔记树/公开.md")).unwrap();
        assert!(visible_file.contains("[已隐藏笔记]"));
        assert!(!visible_file.contains("私密区"));
        assert!(visible_file.contains("[[笔记树/例外可见|例外]]"));
        let allowed_file = std::fs::read_to_string(dir.join("笔记树/例外可见.md")).unwrap();
        assert!(allowed_file.contains("notable_ai_visibility: \"allow\""));
        let manifest: Manifest = serde_json::from_str(
            &std::fs::read_to_string(dir.join("notable-export.json")).unwrap(),
        )
        .unwrap();
        assert!(manifest.excluded_private);
        assert_eq!(manifest.notes.len(), 2);
        assert_eq!(manifest.boards[0].columns[0].cards.len(), 2);

        let preview = preview_import(&conn, &dir).unwrap();
        assert_eq!(preview.summary.changed_boards, 0);
        assert_eq!(preview.summary.conflicts, 0);

        let fresh = mem();
        apply_import(&fresh, &dir, &HashMap::new()).unwrap();
        let notes = db::list_notes_for_export(&fresh).unwrap();
        assert_eq!(notes.len(), 2);
        let allowed_new = notes.iter().find(|n| n.title == "例外可见").unwrap();
        assert_eq!(allowed_new.ai_visibility, "allow");
        let visible_new = notes.iter().find(|n| n.title == "公开").unwrap();
        let content = db::get_note(&fresh, visible_new.id).unwrap().unwrap().content;
        assert!(content.contains("[已隐藏笔记]"));
        assert!(!content.contains("秘密"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_disambiguates_duplicate_titles_and_roundtrips_both() {
        let conn = mem();
        db::create_note(&conn, None, "同名", "第一篇").unwrap();
        db::create_note(&conn, None, "同名", "第二篇").unwrap();
        let dir = temp_dir("duplicate");
        export_package(&conn, &dir, &mut |_, _| {}).unwrap();
        assert!(dir.join("笔记树/同名.md").exists());
        assert!(dir.join("笔记树/同名 (2).md").exists());
        let fresh = mem();
        apply_import(&fresh, &dir, &HashMap::new()).unwrap();
        let notes = db::list_notes_for_export(&fresh).unwrap();
        assert_eq!(notes.iter().filter(|n| n.title == "同名").count(), 2);
        assert_eq!(
            notes
                .iter()
                .filter(|n| n.content == "第一篇" || n.content == "第二篇")
                .count(),
            2
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reexport_same_directory_replaces_package_and_ignores_position_gaps() {
        let conn = mem();
        let note = db::create_note(&conn, None, "普通笔记", "正文").unwrap();
        let board = db::create_board(&conn, "项目看板").unwrap();
        let col_drop = db::create_column(&conn, board, "待删除列").unwrap();
        let col_keep = db::create_column(&conn, board, "保留列").unwrap();
        db::create_board_note(&conn, col_drop).unwrap();
        let task1 = db::create_board_note(&conn, col_keep).unwrap();
        let task2 = db::create_board_note(&conn, col_keep).unwrap();
        db::update_note(&conn, task1, "任务一", "一").unwrap();
        db::update_note(&conn, task2, "任务二", "二").unwrap();
        let data = db::board_data(&conn, board).unwrap();
        let first_card = data
            .cards
            .iter()
            .find(|c| c.note_id == task1)
            .unwrap()
            .id;
        db::delete_card(&conn, first_card).unwrap();
        db::delete_column(&conn, col_drop).unwrap();
        db::create_card(&conn, col_keep, note).unwrap();

        let dir = temp_dir("reexport");
        export_package(&conn, &dir, &mut |_, _| {}).unwrap();
        export_package(&conn, &dir, &mut |_, _| {}).unwrap();
        let mut files = Vec::new();
        collect_md_files(&dir, "", &mut files).unwrap();
        assert!(files.iter().all(|(p, _)| !p.contains(" (2)")));
        let mut uids = HashSet::new();
        for (_, path) in &files {
            let raw = std::fs::read_to_string(path).unwrap();
            let (meta, _) = parse_frontmatter_meta(&raw);
            assert!(uids.insert(meta.uid.unwrap()));
        }
        let preview = preview_import(&conn, &dir).unwrap();
        assert_eq!(preview.summary.changed_boards, 0);
        assert_eq!(preview.summary.conflicts, 0);
        assert!(preview.warnings.is_empty(), "warnings={:?}", preview.warnings);
        assert_eq!(preview.summary.unchanged, preview.notes.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn roundtrip_preserves_edge_titles_tree_boards_and_visibility_losslessly() {
        let conn = mem();
        let empty = db::create_note(&conn, None, "", "空标题正文").unwrap();
        let special = db::create_note(
            &conn,
            None,
            "  a/b\\c:d*e?f\"g<h>i|j\u{0007}\nline.  ",
            "特殊标题正文",
        )
        .unwrap();
        let reserved = db::create_note(&conn, None, "CON", "保留设备名").unwrap();
        let long_title = format!("{}😀", "长标题".repeat(30));
        let long_note = db::create_note(&conn, None, &long_title, "长标题正文").unwrap();
        let collision_a = db::create_note(&conn, None, "A/B", "碰撞一").unwrap();
        let collision_b = db::create_note(&conn, None, "A:B", "碰撞二").unwrap();
        let parent = db::create_note(&conn, None, "同名", "父正文").unwrap();
        let child = db::create_note(&conn, Some(parent), "同名", "子正文").unwrap();
        let mut deep = child;
        for i in 0..6 {
            deep = db::create_note(&conn, Some(deep), &format!("层级 {i}"), &format!("深 {i}"))
                .unwrap();
        }
        let private_root = db::create_note(&conn, None, "私密根", "私密正文").unwrap();
        let allowed = db::create_note(&conn, Some(private_root), "例外可见", "例外正文").unwrap();
        db::set_note_ai_visibility(&conn, private_root, "private").unwrap();
        db::set_note_ai_visibility(&conn, allowed, "allow").unwrap();
        let denied = db::create_note(&conn, None, "单笔记隐藏", "隐藏正文").unwrap();
        db::set_note_ai_visibility(&conn, denied, "deny").unwrap();
        let original_links = format!(
            "---\nuser_key: keep\n---\n子 [同名](note:{child})、空 [空](note:{empty})、例外 [例外](note:{allowed})；手写 [[未收录]] 与 `[代码](note:{child})`。"
        );
        let linked = db::create_note(&conn, None, "链接来源", &original_links).unwrap();
        let external = db::open_or_create_external_note(&conn, "临时外部", "外部内容", "C:/tmp/外部.md")
            .unwrap();
        let trashed = db::create_note(&conn, None, "回收站笔记", "不应导出").unwrap();
        db::delete_note(&conn, trashed).unwrap();

        let board = db::create_board(&conn, "项目/看板: A").unwrap();
        let col_a = db::create_column(&conn, board, "待办/列").unwrap();
        let col_b = db::create_column(&conn, board, "待办:列").unwrap();
        let board_note_a = db::create_board_note(&conn, col_a).unwrap();
        let board_note_b = db::create_board_note(&conn, col_a).unwrap();
        let board_note_c = db::create_board_note(&conn, col_b).unwrap();
        db::update_note(&conn, board_note_a, "看板任务/一", "任务一").unwrap();
        db::update_note(&conn, board_note_b, "看板任务:一", "任务二").unwrap();
        db::update_note(&conn, board_note_c, "", "空标题任务").unwrap();
        db::create_card(&conn, col_a, linked).unwrap();
        db::create_card(&conn, col_a, allowed).unwrap();
        let card_to_move = db::create_card(&conn, col_b, linked).unwrap();
        let first_col_b_card = db::board_data(&conn, board)
            .unwrap()
            .cards
            .iter()
            .find(|c| c.column_id == col_b && c.note_id != linked)
            .unwrap()
            .id;
        db::move_card(&conn, card_to_move, col_b, Some(first_col_b_card)).unwrap();
        let default_board = db::list_boards(&conn).unwrap()[0].id;
        let default_col = db::board_data(&conn, default_board).unwrap().columns[0].id;
        db::create_card(&conn, default_col, denied).unwrap();

        let dir = temp_dir("edge-roundtrip");
        export_package(&conn, &dir, &mut |_, _| {}).unwrap();
        let source_manifest = read_manifest(&dir);
        assert!(!dir.join("笔记树/临时外部.md").exists());
        assert!(!dir.join("笔记树/回收站笔记.md").exists());
        assert!(source_manifest.notes.len() >= 16);

        let fresh = mem();
        for board in db::list_boards(&fresh).unwrap() {
            db::delete_board(&fresh, board.id).unwrap();
        }
        let preview = preview_import(&fresh, &dir).unwrap();
        assert_eq!(preview.summary.new_notes, source_manifest.notes.len());
        assert!(!preview.notes.iter().any(|n| n.title == "临时外部" || n.title == "回收站笔记"));
        apply_import(&fresh, &dir, &HashMap::new()).unwrap();

        let notes = db::list_notes_for_export(&fresh).unwrap();
        assert_eq!(notes.len(), source_manifest.notes.len());
        assert_eq!(
            notes.iter().filter(|n| n.board_only).count(),
            source_manifest.notes.iter().filter(|n| n.board_only).count()
        );
        let by_uid: HashMap<&str, &db::ExportNote> =
            notes.iter().map(|n| (n.uid.as_str(), n)).collect();
        let source_by_uid: HashMap<&str, &ManifestNote> = source_manifest
            .notes
            .iter()
            .map(|n| (n.uid.as_str(), n))
            .collect();
        for (uid, mnote) in &source_by_uid {
            let note = by_uid.get(uid).unwrap_or_else(|| panic!("missing uid {uid}"));
            assert_eq!(note.title, mnote.title);
            assert_eq!(note.board_only, mnote.board_only);
            assert_eq!(db::normalize_ai_visibility(&note.ai_visibility), mnote.ai_visibility);
        }
        let imported_by_uid: HashMap<&str, &db::ExportNote> = notes.iter().map(|n| (n.uid.as_str(), n)).collect();
        for imported in &notes {
            let source = source_by_uid.get(imported.uid.as_str()).unwrap();
            let imported_parent_uid = imported
                .parent_id
                .and_then(|pid| notes.iter().find(|n| n.id == pid))
                .map(|p| p.uid.as_str());
            assert_eq!(imported_parent_uid, source.parent_uid.as_deref(), "parent mismatch for {}", imported.title);
        }
        let linked_uid = source_manifest
            .notes
            .iter()
            .find(|n| n.title == "链接来源")
            .unwrap()
            .uid
            .clone();
        let linked_new = imported_by_uid.get(linked_uid.as_str()).unwrap();
        let linked_content = db::get_note(&fresh, linked_new.id).unwrap().unwrap().content;
        assert!(linked_content.starts_with("---\nuser_key: keep\n---\n"));
        assert!(linked_content.contains(&format!("[同名](note:{})", by_uid.values().find(|n| n.title == "同名" && n.parent_id.is_some() && n.board_only == false).map(|n| n.id).unwrap_or(0))));
        assert!(linked_content.contains("手写 [[未收录]]"));
        assert!(linked_content.contains(&format!("`[代码](note:{child})`")));
        let empty_new = notes.iter().find(|n| n.uid == source_manifest.notes.iter().find(|n| n.title.is_empty() && !n.board_only && n.ai_visibility == "inherit").map(|n| n.uid.as_str()).unwrap_or("")).unwrap();
        assert!(linked_content.contains(&format!("[空](note:{})", empty_new.id)));
        assert!(!linked_content.contains("[已隐藏笔记]"));

        let dir2 = temp_dir("edge-reexport");
        export_package(&fresh, &dir2, &mut |_, _| {}).unwrap();
        let roundtrip_manifest = read_manifest(&dir2);
        let a = serde_json::to_value(&source_manifest).unwrap();
        let b = serde_json::to_value(&roundtrip_manifest).unwrap();
        assert_eq!(a["notes"], b["notes"], "manifest notes changed after round-trip");
        assert_eq!(a["boards"], b["boards"], "manifest boards changed after round-trip");

        let preview_again = preview_import(&fresh, &dir).unwrap();
        assert_eq!(preview_again.summary.conflicts, 0);
        assert_eq!(preview_again.summary.unchanged, source_manifest.notes.len());
        let _ = (special, reserved, long_note, collision_a, collision_b, deep, external);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn preview_is_read_only_and_failed_import_rolls_back_sqlite() {
        let conn = mem();
        let note = db::create_note(&conn, None, "基础", "原始内容").unwrap();
        let board = db::create_board(&conn, "看板").unwrap();
        let col = db::create_column(&conn, board, "列").unwrap();
        let task = db::create_board_note(&conn, col).unwrap();
        db::update_note(&conn, task, "任务", "任务正文").unwrap();
        let dir = temp_dir("sqlite-truth");
        export_package(&conn, &dir, &mut |_, _| {}).unwrap();
        let file = dir.join("笔记树/基础.md");
        let original_file = std::fs::read(&file).unwrap();
        let modified = String::from_utf8(original_file.clone())
            .unwrap()
            .replace("原始内容", "文件外部修改");
        std::fs::write(&file, modified.as_bytes()).unwrap();
        let modified_bytes = std::fs::read(&file).unwrap();
        let before = db::list_notes_for_export(&conn).unwrap();
        let preview = preview_import(&conn, &dir).unwrap();
        assert_eq!(preview.summary.updated_notes, 1);
        assert_eq!(db::get_note(&conn, note).unwrap().unwrap().content, "原始内容");
        assert_eq!(std::fs::read(&file).unwrap(), modified_bytes);
        assert_eq!(
            db::list_notes_for_export(&conn).unwrap().len(),
            before.len()
        );
        // 重复预览仍只读，文件外部修改不会自动写回 SQLite。
        let preview2 = preview_import(&conn, &dir).unwrap();
        assert_eq!(preview2.summary.updated_notes, 1);
        assert_eq!(db::get_note(&conn, note).unwrap().unwrap().content, "原始内容");

        // 损坏的 manifest 不会修改 SQLite。
        let bad_dir = temp_dir("bad-manifest");
        std::fs::copy(dir.join("notable-export.json"), bad_dir.join("notable-export.json")).unwrap();
        std::fs::write(bad_dir.join("notable-export.json"), b"{not-json").unwrap();
        assert!(preview_import(&conn, &bad_dir).is_err());
        assert!(apply_import(&conn, &bad_dir, &HashMap::new()).is_err());
        assert_eq!(db::get_note(&conn, note).unwrap().unwrap().content, "原始内容");

        // 导入中途失败（重复卡片 UID）必须整体回滚，不能留下半成品笔记。
        let rollback_dir = temp_dir("rollback");
        export_package(&conn, &rollback_dir, &mut |_, _| {}).unwrap();
        let manifest_path = rollback_dir.join("notable-export.json");
        let mut manifest: Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        let card = manifest["boards"][1]["columns"][0]["cards"][0].clone();
        manifest["boards"][1]["columns"][0]["cards"]
            .as_array_mut()
            .unwrap()
            .push(card);
        std::fs::write(&manifest_path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
        let fresh = mem();
        let before_notes = db::list_notes_for_export(&fresh).unwrap().len();
        let before_boards = db::list_boards(&fresh).unwrap().len();
        assert!(apply_import(&fresh, &rollback_dir, &HashMap::new()).is_err());
        assert_eq!(db::list_notes_for_export(&fresh).unwrap().len(), before_notes);
        assert_eq!(db::list_boards(&fresh).unwrap().len(), before_boards);
        let _ = (board, original_file);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&bad_dir);
        let _ = std::fs::remove_dir_all(&rollback_dir);
    }

    #[test]
    fn permission_matrix_export_excludes_hidden_notes_without_leaking_tokens() {
        let conn = mem();
        let token = "PM_EXPORT_SECRET_4c8e";
        let visible = db::create_note(&conn, None, "公开", "公开正文").unwrap();
        let private_root = db::create_note(&conn, None, "私密导出标题", &format!("{token} 私密正文")).unwrap();
        let hidden_child = db::create_note(&conn, Some(private_root), "继承隐藏", &format!("{token} 子正文")).unwrap();
        let allowed = db::create_note(&conn, Some(private_root), "例外可见", "例外正文").unwrap();
        let denied = db::create_note(&conn, None, "单笔记隐藏", &format!("{token} 拒绝正文")).unwrap();
        db::set_note_ai_visibility(&conn, private_root, "private").unwrap();
        db::set_note_ai_visibility(&conn, allowed, "allow").unwrap();
        db::set_note_ai_visibility(&conn, denied, "deny").unwrap();
        db::update_note(
            &conn,
            visible,
            "公开",
            &format!(
                "链接 [私密标题](note:{private_root}) [继承](note:{hidden_child}) [例外](note:{allowed}) [拒绝](note:{denied})"
            ),
        )
        .unwrap();
        let board = db::create_board(&conn, "看板").unwrap();
        let col = db::create_column(&conn, board, "列").unwrap();
        db::create_card(&conn, col, visible).unwrap();
        db::create_card(&conn, col, private_root).unwrap();
        db::create_card(&conn, col, hidden_child).unwrap();
        db::create_card(&conn, col, denied).unwrap();
        db::create_card(&conn, col, allowed).unwrap();

        let dir = temp_dir("permission-export");
        let bundle = collect_export_bundle(&conn, true).unwrap();
        export_bundle(&bundle, &dir, &mut |_, _| {}).unwrap();
        let manifest_raw = std::fs::read_to_string(dir.join("notable-export.json")).unwrap();
        assert!(!manifest_raw.contains(token));
        assert!(!manifest_raw.contains("私密导出标题"));
        assert!(!manifest_raw.contains("继承隐藏"));
        for path in all_package_files(&dir) {
            let raw = std::fs::read(&path).unwrap_or_default();
            let text = String::from_utf8_lossy(&raw);
            assert!(!text.contains(token), "secret token leaked in {}", path.display());
            assert!(!text.contains("私密导出标题"), "hidden title leaked in {}", path.display());
        }
        let manifest = read_manifest(&dir);
        assert_eq!(manifest.notes.len(), 2);
        assert!(manifest.notes.iter().all(|n| n.title == "公开" || n.title == "例外可见"));
        let visible_file = std::fs::read_to_string(dir.join("笔记树/公开.md")).unwrap();
        assert!(visible_file.contains("[已隐藏笔记]"));
        assert!(visible_file.contains("[[笔记树/例外可见|例外]]"));
        assert!(!visible_file.contains("note:"));

        let fresh = mem();
        apply_import(&fresh, &dir, &HashMap::new()).unwrap();
        let notes = db::list_notes_for_export(&fresh).unwrap();
        assert_eq!(notes.len(), 2);
        assert!(!notes.iter().any(|n| n.title == "私密导出标题" || n.title == "继承隐藏" || n.title == "单笔记隐藏"));
        let allowed_new = notes.iter().find(|n| n.title == "例外可见").unwrap();
        assert_eq!(allowed_new.ai_visibility, "allow");
        assert_eq!(allowed_new.parent_id, None);
        let boards = db::list_boards(&fresh).unwrap();
        let cards = boards
            .iter()
            .flat_map(|b| db::board_data(&fresh, b.id).unwrap().cards)
            .count();
        assert_eq!(cards, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn transform_replaces_unresolved_and_image_note_links_without_leaks() {
        let mut id_to_path = HashMap::new();
        id_to_path.insert(2, "笔记树/图片.md".to_string());
        let mut id_to_uid = HashMap::new();
        id_to_uid.insert(2, "uid-2".to_string());
        let mut id_to_title = HashMap::new();
        id_to_title.insert(2, "图片".to_string());
        let mut excluded = HashSet::new();
        excluded.insert(3);
        let mut links = Vec::new();
        let out = transform_links_to_wikilinks(
            "![图](note:2) [失效](note:99) [秘密](note:3)",
            &id_to_path,
            &id_to_uid,
            &id_to_title,
            Some(&excluded),
            &mut links,
        );
        assert!(out.contains("[[笔记树/图片|图]]"));
        assert!(out.contains("失效"));
        assert!(!out.contains("失效]("));
        assert!(out.contains("[已隐藏笔记]"));
        assert!(!out.contains("note:"));
        assert_eq!(links.len(), 1);

        let (meta, _) = parse_frontmatter_meta("---\nnotable_id: u1\n---\n正文\n");
        assert!(!meta.parent_present);
        let (meta, _) =
            parse_frontmatter_meta("---\nnotable_id: u1\nnotable_parent: null\n---\n正文\n");
        assert!(meta.parent_present);
        assert!(meta.parent_uid.is_none());
        assert_eq!(normalize_path("a/b.markdown"), "a/b");
        assert_eq!(normalize_path("/a/b.md"), "a/b");
    }

}
