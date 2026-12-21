//! Property lists as rows of keys, types and values, as Xcode shows them:
//! read from the XML, and changed in it. A change writes only what it
//! changes, so comments, the layout and everything else stay as they are.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use oxide_ui::kit::widgets::OutlineAct;
use oxide_workbench::language::{
    OutlineCell, OutlineCellEditor as Editor, OutlineChange, OutlineContribution, OutlineRow,
};

use crate::dom::{self, Doc};
use crate::plist::{self, Value};

const TYPES: &[&str] = &[
    "Dictionary",
    "Array",
    "String",
    "Number",
    "Boolean",
    "Date",
    "Data",
];
const YES_NO: &[&str] = &["YES", "NO"];
const NEW_KEY: &str = "New item";
/// Stands for a new line while a string is edited on one.
const RETURN: char = '\u{21b5}';
/// A longer string is edited in the text, and so is more data.
const LONG_STRING: usize = 16 << 10;
const LONG_DATA: usize = 1 << 10;
/// How much of a value a row keeps to show.
const SHOWN: usize = 400;

pub fn contribution() -> OutlineContribution {
    OutlineContribution {
        extensions: crate::PLISTS.to_vec(),
        title: "Property List",
        columns: vec!["Key", "Type", "Value"],
        read,
        text: |t, row, column| Ok(File::new(t)?.edit_text(row, column)),
        act: |t, act| File::new(t)?.act(act),
        copy: |t, row| File::new(t).ok()?.copy(row),
    }
}

/// A value and its key in the document.
struct Item {
    key: Option<usize>,
    node: usize,
    depth: usize,
    /// The row it's in.
    parent: Option<usize>,
    /// The key, or for an array's item its number.
    name: String,
}

struct File<'a> {
    text: &'a str,
    doc: Doc,
    items: Vec<Item>,
}

fn read(text: &str) -> Result<Vec<OutlineRow>, String> {
    let f = File::new(text)?;
    let mut paths: Vec<String> = Vec::with_capacity(f.items.len());
    // How often each path was met: a key can be there twice.
    let mut met: HashMap<String, usize> = HashMap::new();
    let mut inside = vec![0; f.items.len()];
    for p in f.items.iter().filter_map(|i| i.parent) {
        inside[p] += 1;
    }
    let rows = f.items.iter().enumerate();
    Ok(rows
        .map(|(r, i)| {
            let mut path = match i.parent {
                Some(p) => format!("{}\u{1f}{}", paths[p], i.name),
                None => String::new(),
            };
            let n = met.entry(path.clone()).or_default();
            *n += 1;
            if *n > 1 {
                path.push_str(&format!("\u{1e}{n}"));
            }
            paths.push(path.clone());
            OutlineRow {
                depth: i.depth,
                expandable: f.is_container(r),
                key: path,
                cells: vec![
                    OutlineCell {
                        text: i.name.chars().take(SHOWN).collect(),
                        editor: if i.key.is_some() {
                            Editor::Text
                        } else {
                            Editor::Fixed
                        },
                    },
                    OutlineCell {
                        text: f.kind(r).into(),
                        editor: Editor::Choice(TYPES),
                    },
                    f.value_cell(r, inside[r]),
                ],
            }
        })
        .collect())
}

fn hex(bytes: &[u8]) -> String {
    let groups: Vec<String> = bytes
        .chunks(4)
        .map(|c| c.iter().map(|b| format!("{b:02x}")).collect())
        .collect();
    groups.join(" ")
}

fn parse_hex(s: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = s
        .trim()
        .trim_start_matches("0x")
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '<' | '>'))
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    let (pairs, []) = digits.as_chunks::<2>() else {
        return None;
    };
    Some(pairs.iter().map(|[a, b]| a << 4 | b).collect())
}

/// A date as people write one, made the format's: a space for the `T`, no
/// `Z`, no seconds, or no time.
fn loose_date(s: &str) -> Option<String> {
    let t = s
        .trim()
        .trim_end_matches(['Z', 'z'])
        .replace([' ', 't'], "T");
    let full = match t.split_once('T') {
        None => format!("{t}T00:00:00Z"),
        Some((_, time)) if time.matches(':').count() == 1 => format!("{t}:00Z"),
        Some(_) => format!("{t}Z"),
    };
    plist::parse_date(&full).map(|_| full)
}

/// `value` as a `kind`, keeping what can be kept.
fn convert(value: Value, kind: &str) -> Value {
    // What it says as text.
    let text = match &value {
        Value::String(s) => s.clone(),
        Value::Integer(n) => n.to_string(),
        Value::Real(r) => plist::real_text(*r),
        Value::Bool(b) => if *b { "YES" } else { "NO" }.into(),
        Value::Date(d) => plist::date_text(*d).unwrap_or_default(),
        Value::Data(d) => String::from_utf8(d.clone()).unwrap_or_default(),
        _ => String::new(),
    };
    match (kind, value) {
        ("Dictionary", Value::Array(a)) => {
            let mut taken = HashSet::new();
            Value::Dict(
                a.into_iter()
                    .map(|v| (unique(NEW_KEY, &mut taken), v))
                    .collect(),
            )
        }
        ("Dictionary", _) => Value::Dict(Vec::new()),
        ("Array", Value::Dict(d)) => Value::Array(d.into_iter().map(|(_, v)| v).collect()),
        ("Array", _) => Value::Array(Vec::new()),
        ("Number", Value::Bool(b)) => Value::Integer(b.into()),
        ("Number", _) => plist::parse_integer(&text)
            .map(Value::Integer)
            .or_else(|| plist::parse_real(&text).map(Value::Real))
            .unwrap_or(Value::Integer(0)),
        ("Boolean", Value::Integer(n)) => Value::Bool(n != 0),
        ("Boolean", Value::Real(r)) => Value::Bool(r != 0.0),
        ("Boolean", _) => Value::Bool(matches!(
            text.trim().to_lowercase().as_str(),
            "yes" | "true" | "1"
        )),
        ("Date", _) => Value::Date(
            loose_date(&text)
                .and_then(|d| plist::parse_date(&d))
                .unwrap_or_else(now),
        ),
        ("Data", _) => Value::Data(text.into_bytes()),
        _ => Value::String(text),
    }
}

/// This second, since 2001 began.
fn now() -> f64 {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    unix as f64 - 978_307_200.0
}

/// `key`, or with the first number that makes it one not `taken`.
fn unique(key: &str, taken: &mut HashSet<String>) -> String {
    let mut out = key.to_string();
    let mut n = 1;
    while !taken.insert(out.clone()) {
        n += 1;
        out = format!("{key} - {n}");
    }
    out
}

/// The white space `at`'s line starts with.
fn indent_at(text: &str, at: usize) -> &str {
    let line = &text[text[..at].rfind('\n').map_or(0, |n| n + 1)..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

impl<'a> File<'a> {
    fn new(text: &'a str) -> Result<Self, String> {
        let doc = dom::parse(text);
        let root = plist::root(&doc, text)?;
        let mut f = Self {
            text,
            doc,
            items: Vec::new(),
        };
        f.walk(None, root, None, "Root".into())?;
        Ok(f)
    }

    fn walk(
        &mut self,
        key: Option<usize>,
        node: usize,
        parent: Option<usize>,
        name: String,
    ) -> Result<(), String> {
        let depth = parent.map_or(0, |p| self.items[p].depth + 1);
        if depth > plist::MAX_DEPTH {
            return Err("It's nested too deep".into());
        }
        let row = self.items.len();
        self.items.push(Item {
            key,
            node,
            depth,
            parent,
            name,
        });
        let children: Vec<usize> = self.doc.elements(node).collect();
        match self.doc.nodes[node].name.as_str() {
            "array" => {
                for (i, c) in children.into_iter().enumerate() {
                    self.walk(None, c, Some(row), format!("Item {i}"))?;
                }
            }
            "dict" => {
                let mut children = children.into_iter();
                while let Some(k) = children.next() {
                    let line = || {
                        let at = self.doc.nodes[k].start.start;
                        self.text[..at].matches('\n').count() + 1
                    };
                    if self.doc.nodes[k].name != "key" {
                        let name = &self.doc.nodes[k].name;
                        return Err(format!(
                            "A '{name}' has no 'key' before it (line {})",
                            line()
                        ));
                    }
                    let name = plist::text_of(&self.doc, self.text, k)?;
                    let v = children
                        .next()
                        .filter(|v| self.doc.nodes[*v].name != "key")
                        .ok_or_else(|| {
                            format!("The key '{name}' has no value (line {})", line())
                        })?;
                    self.walk(Some(k), v, Some(row), name)?;
                }
            }
            "string" | "integer" | "real" | "true" | "false" | "date" | "data" => {}
            other => return Err(format!("'{other}' isn't a kind of value")),
        }
        Ok(())
    }

    fn name(&self, row: usize) -> &str {
        &self.doc.nodes[self.items[row].node].name
    }

    fn is_container(&self, row: usize) -> bool {
        matches!(self.name(row), "dict" | "array")
    }

    fn kind(&self, row: usize) -> &'static str {
        match self.name(row) {
            "dict" => "Dictionary",
            "array" => "Array",
            "integer" | "real" => "Number",
            "true" | "false" => "Boolean",
            "date" => "Date",
            "data" => "Data",
            _ => "String",
        }
    }

    /// A value's text as the file has it.
    fn raw(&self, row: usize) -> String {
        plist::text_of(&self.doc, self.text, self.items[row].node).unwrap_or_default()
    }

    fn value_cell(&self, row: usize, inside: usize) -> OutlineCell {
        let cell = |text: String, editor| OutlineCell { text, editor };
        match self.name(row) {
            "dict" | "array" => {
                let items = if inside == 1 { "item" } else { "items" };
                cell(format!("({inside} {items})"), Editor::Fixed)
            }
            "true" => cell("YES".into(), Editor::Choice(YES_NO)),
            "false" => cell("NO".into(), Editor::Choice(YES_NO)),
            "data" => match plist::parse_data(&self.raw(row)) {
                Some(d) => {
                    let more = if d.len() > 32 { "\u{2026}" } else { "" };
                    let bytes = if d.len() == 1 { "byte" } else { "bytes" };
                    let shown = hex(&d[..d.len().min(32)]);
                    cell(
                        format!("<{shown}{more}> ({} {bytes})", d.len()),
                        if d.len() > LONG_DATA {
                            Editor::Fixed
                        } else {
                            Editor::Text
                        },
                    )
                }
                // Not Base64: shown as it is, to be put right.
                None => cell(
                    self.raw(row).trim().chars().take(SHOWN).collect(),
                    Editor::Text,
                ),
            },
            "string" => {
                let s = self.raw(row);
                // One line can't stand for these.
                let hard = s.len() > LONG_STRING
                    || s.chars()
                        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
                    || (s.contains('\n') && s.contains(RETURN));
                cell(
                    s.chars().take(SHOWN + 1).collect(),
                    if hard { Editor::Fixed } else { Editor::Text },
                )
            }
            _ => cell(self.raw(row).trim().to_string(), Editor::Text),
        }
    }

    fn edit_text(&self, row: usize, column: usize) -> String {
        let Some(i) = self.items.get(row) else {
            return String::new();
        };
        match (column, self.name(row)) {
            (0, _) => i.name.clone(),
            (1, _) => self.kind(row).into(),
            (_, "string") => self.raw(row).replace('\n', &RETURN.to_string()),
            (_, "data") => {
                plist::parse_data(&self.raw(row)).map_or_else(|| self.raw(row), |d| hex(&d))
            }
            (_, "true") => "YES".into(),
            (_, "false") => "NO".into(),
            _ => self.raw(row).trim().to_string(),
        }
    }

    /// The rows an item takes, with those in it.
    fn held(&self, row: usize) -> usize {
        let d = self.items[row].depth;
        1 + self.items[row + 1..]
            .iter()
            .take_while(|i| i.depth > d)
            .count()
    }

    /// The item before or after `row` in the same value.
    fn sibling(&self, row: usize, down: bool) -> Option<usize> {
        let i = &self.items[row];
        if down {
            let next = row + self.held(row);
            (self.items.get(next)?.parent == i.parent).then_some(next)
        } else {
            (0..row)
                .rev()
                .take_while(|r| self.items[*r].depth >= i.depth)
                .find(|r| self.items[*r].depth == i.depth)
        }
    }

    /// An item in the text, its key included.
    fn range(&self, row: usize) -> Range<usize> {
        let i = &self.items[row];
        let first = i.key.unwrap_or(i.node);
        self.doc.nodes[first].start.start..self.doc.nodes[i.node].range().end
    }

    /// The keys in the dictionary that's `row`, but for `except`'s.
    fn keys(&self, row: usize, except: Option<usize>) -> HashSet<String> {
        self.items
            .iter()
            .enumerate()
            .filter(|(r, i)| i.parent == Some(row) && Some(*r) != except)
            .map(|(_, i)| i.name.clone())
            .collect()
    }

    /// One level of the file's indentation.
    fn unit(&self) -> &str {
        self.items
            .iter()
            .find_map(|i| {
                let parent = &self.items[i.parent?];
                let outer = indent_at(self.text, self.doc.nodes[parent.node].start.start);
                let own = indent_at(
                    self.text,
                    self.doc.nodes[i.key.unwrap_or(i.node)].start.start,
                );
                own.strip_prefix(outer).filter(|u| !u.is_empty())
            })
            .unwrap_or("\t")
    }

    /// The indentation of what's in container `row`.
    fn inner_indent(&self, row: usize) -> String {
        match self.items.get(row + 1).filter(|i| i.parent == Some(row)) {
            Some(_) => indent_at(self.text, self.range(row + 1).start).to_string(),
            None => {
                let own = indent_at(self.text, self.doc.nodes[self.items[row].node].start.start);
                format!("{own}{}", self.unit())
            }
        }
    }

    /// A value as elements, its first line without the indentation.
    fn elements(&self, value: &Value, indent: &str) -> Result<String, String> {
        let mut out = String::new();
        plist::write(value, indent, self.unit(), &mut out)?;
        Ok(out[indent.len()..].trim_end().to_string())
    }

    fn value(&self, row: usize) -> Value {
        plist::value_of(&self.doc, self.text, self.items[row].node, 0)
            // Not what its type says it is: what it says.
            .unwrap_or_else(|_| Value::String(self.raw(row)))
    }

    fn act(&self, act: &OutlineAct) -> Result<OutlineChange, String> {
        let row = match act {
            OutlineAct::Set { row, .. }
            | OutlineAct::Add { row, .. }
            | OutlineAct::Remove { row }
            | OutlineAct::Move { row, .. }
            | OutlineAct::Duplicate { row }
            | OutlineAct::Paste { row, .. } => *row,
        };
        let item = self.items.get(row).ok_or("That row isn't there any more")?;
        let node = &self.doc.nodes[item.node];
        match act {
            OutlineAct::Set { column, text, .. } => {
                let edit = match column {
                    0 => {
                        let (Some(k), Some(p)) = (item.key, item.parent) else {
                            return Err("It has no key".into());
                        };
                        if self.keys(p, Some(row)).contains(text) {
                            return Err(format!("There's another '{text}' here"));
                        }
                        let k = &self.doc.nodes[k];
                        let new = format!("<key>{}</key>", plist::escape(text));
                        (k.range(), new)
                    }
                    1 => {
                        let indent = indent_at(self.text, node.start.start);
                        let new = self.elements(&convert(self.value(row), text), indent)?;
                        (node.range(), new)
                    }
                    _ => (node.range(), self.new_value(row, text)?),
                };
                Ok(OutlineChange {
                    edits: vec![edit],
                    select: row,
                })
            }
            OutlineAct::Add { inside, .. } => {
                self.insert(row, *inside, vec![(None, Value::String(String::new()))])
            }
            OutlineAct::Paste { inside, text, .. } => self.insert(row, *inside, pasted(text)),
            OutlineAct::Remove { .. } => {
                let parent = item.parent.ok_or("The root can't be removed")?;
                let Range { mut start, mut end } = self.range(row);
                // Its lines whole, when nothing else is on them.
                let line = self.text[..start].rfind('\n').map_or(0, |n| n + 1);
                let rest = self.text[end..].find('\n').map(|n| end + n);
                if let Some(rest) = rest
                    && self.text[line..start].trim().is_empty()
                    && self.text[end..rest].trim().is_empty()
                {
                    (start, end) = (line, rest + 1);
                }
                Ok(OutlineChange {
                    edits: vec![(start..end, String::new())],
                    select: match (self.sibling(row, true), self.sibling(row, false)) {
                        (Some(_), _) => row,
                        (None, Some(before)) => before,
                        _ => parent,
                    },
                })
            }
            OutlineAct::Move { down, .. } => {
                let other = self
                    .sibling(row, *down)
                    .ok_or("There's nowhere to move it")?;
                let (a, b) = (self.range(row), self.range(other));
                let (ta, tb) = (&self.text[a.clone()], &self.text[b.clone()]);
                Ok(OutlineChange {
                    edits: vec![(a.clone(), tb.to_string()), (b.clone(), ta.to_string())],
                    select: if *down { row + self.held(other) } else { other },
                })
            }
            OutlineAct::Duplicate { .. } => {
                let parent = item.parent.ok_or("A property list holds one value")?;
                let range = self.range(row);
                let mut new = format!("\n{}", indent_at(self.text, range.start));
                let from = match item.key {
                    Some(k) => {
                        let key = unique(&item.name, &mut self.keys(parent, None));
                        new.push_str(&format!("<key>{}</key>", plist::escape(&key)));
                        self.doc.nodes[k].range().end
                    }
                    None => range.start,
                };
                new.push_str(&self.text[from..range.end]);
                Ok(OutlineChange {
                    edits: vec![(range.end..range.end, new)],
                    select: row + self.held(row),
                })
            }
        }
    }

    /// The element for `row`'s value, typed as `text`.
    fn new_value(&self, row: usize, text: &str) -> Result<String, String> {
        let node = &self.doc.nodes[self.items[row].node];
        let plain = |tag: &str, s: &str| format!("<{tag}>{}</{tag}>", plist::escape(s));
        Ok(match self.name(row) {
            "string" => {
                let old = self.raw(row);
                match old.contains('\n') {
                    true => plain("string", &text.replace(RETURN, "\n")),
                    false => plain("string", text),
                }
            }
            tag @ ("integer" | "real") => {
                let t = text.trim();
                if tag == "integer" && plist::parse_integer(t).is_some() {
                    plain(tag, t)
                } else {
                    let r = plist::parse_real(t).ok_or("That isn't a number")?;
                    let t = if r.is_finite() {
                        t.to_string()
                    } else {
                        plist::real_text(r)
                    };
                    plain("real", &t)
                }
            }
            "true" | "false" => if text == "YES" { "<true/>" } else { "<false/>" }.into(),
            "date" => {
                let d = loose_date(text).ok_or("A date looks like 2026-01-31T09:00:00Z")?;
                plain("date", &d)
            }
            "data" => {
                let d = parse_hex(text)
                    .ok_or("Data is bytes in hexadecimal, two digits each, like 00ff1c")?;
                self.elements(&Value::Data(d), indent_at(self.text, node.start.start))?
            }
            _ => return Err("Its value is what's in it".into()),
        })
    }

    /// New items after `row`, or first `inside` it.
    fn insert(
        &self,
        row: usize,
        inside: bool,
        new: Vec<(Option<String>, Value)>,
    ) -> Result<OutlineChange, String> {
        let into = match inside {
            true => row,
            false => self.items[row]
                .parent
                .ok_or("A property list holds one value")?,
        };
        if !self.is_container(into) {
            return Err("Only a dictionary or an array holds others".into());
        }
        let indent = self.inner_indent(into);
        let mut taken = self.keys(into, None);
        let mut lines = String::new();
        for (key, value) in new {
            if self.name(into) == "dict" {
                let key = unique(key.as_deref().unwrap_or(NEW_KEY), &mut taken);
                lines.push_str(&format!("\n{indent}<key>{}</key>", plist::escape(&key)));
            }
            lines.push_str(&format!("\n{indent}{}", self.elements(&value, &indent)?));
        }
        let node = &self.doc.nodes[self.items[into].node];
        let edit = if !inside {
            let at = self.range(row).end;
            (at..at, lines)
        } else if self.text[node.inner()].trim().is_empty() {
            // Empty: `<dict/>`, or `<dict></dict>`.
            let (tag, own) = (&node.name, indent_at(self.text, node.start.start));
            (node.range(), format!("<{tag}>{lines}\n{own}</{tag}>"))
        } else {
            let at = node.inner().start;
            (at..at, lines)
        };
        Ok(OutlineChange {
            edits: vec![edit],
            select: if inside {
                row + 1
            } else {
                row + self.held(row)
            },
        })
    }

    /// The item as XML, its key too, starting at the line's start.
    fn copy(&self, row: usize) -> Option<String> {
        self.items.get(row)?;
        let range = self.range(row);
        let indent = format!("\n{}", indent_at(self.text, range.start));
        Some(self.text[range].replace(&indent, "\n"))
    }
}

/// What the clipboard's `text` says: a property list, items as
/// [`File::copy`] gives them, or else a string.
fn pasted(text: &str) -> Vec<(Option<String>, Value)> {
    if let Ok(v) = plist::from_xml(text) {
        return vec![(None, v)];
    }
    let items = || {
        let text = format!("<items>{text}</items>");
        let doc = dom::parse(&text);
        let root = doc.root().filter(|_| doc.errors.is_empty())?;
        let mut out = Vec::new();
        let mut key = None;
        for n in doc.elements(root) {
            if doc.nodes[n].name == "key" {
                key = Some(plist::text_of(&doc, &text, n).ok()?);
            } else {
                out.push((key.take(), plist::value_of(&doc, &text, n, 0).ok()?));
            }
        }
        (!out.is_empty() && key.is_none()).then_some(out)
    };
    items().unwrap_or_else(|| vec![(None, Value::String(text.trim_end().to_string()))])
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "<plist version=\"1.0\">
<dict>
  <!-- What it's called -->
  <key>Name</key>
  <string>A &amp; B</string>
  <key>Sizes</key>
  <array>
    <integer>1</integer> <!-- small -->
    <real>2.5</real>
  </array>
  <key>On</key><true/>
  <key>Empty</key>
  <dict/>
  <key>When</key>
  <date fraction=\"0.25\">2026-01-31T09:30:00Z</date>
  <key>Bytes</key>
  <data>AAEC</data>
</dict>
</plist>
";

    /// The rows, as `depth name type value`.
    fn rows(text: &str) -> Vec<String> {
        read(text)
            .unwrap()
            .iter()
            .map(|r| {
                let c: Vec<&str> = r.cells.iter().map(|c| c.text.as_str()).collect();
                format!("{} {}", r.depth, c.join("|"))
            })
            .collect()
    }

    /// The text after `act`, checked to still be a property list, and the
    /// row it selects.
    fn act(text: &str, act: OutlineAct) -> (String, usize) {
        let c = (contribution().act)(text, &act).unwrap();
        let mut out = text.to_string();
        let mut edits = c.edits;
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        for (r, t) in edits {
            out.replace_range(r, &t);
        }
        plist::from_xml(&out).unwrap();
        assert!(c.select < rows(&out).len());
        (out, c.select)
    }

    fn set(row: usize, column: usize, text: &str) -> OutlineAct {
        OutlineAct::Set {
            row,
            column,
            text: text.into(),
        }
    }

    /// The lines of `new` that aren't in `old`, and those gone from it.
    fn changed(old: &str, new: &str) -> (Vec<String>, Vec<String>) {
        let only = |a: &str, b: &str| {
            a.lines()
                .filter(|l| !b.lines().any(|m| m == *l))
                .map(|l| l.trim().to_string())
                .collect()
        };
        (only(new, old), only(old, new))
    }

    #[test]
    fn rows_are_the_keys_types_and_values() {
        assert_eq!(
            rows(FILE),
            [
                "0 Root|Dictionary|(6 items)",
                "1 Name|String|A & B",
                "1 Sizes|Array|(2 items)",
                "2 Item 0|Number|1",
                "2 Item 1|Number|2.5",
                "1 On|Boolean|YES",
                "1 Empty|Dictionary|(0 items)",
                "1 When|Date|2026-01-31T09:30:00Z",
                "1 Bytes|Data|<000102> (3 bytes)",
            ]
        );
        let r = read(FILE).unwrap();
        assert_eq!(r[0].cells[0].editor, Editor::Fixed);
        assert_eq!(r[3].cells[0].editor, Editor::Fixed, "an array's");
        assert_eq!(r[2].cells[2].editor, Editor::Fixed);
        // Every row's key is its own, a key there twice too.
        let twice = "<plist><dict><key>a</key><true/><key>a</key><true/></dict></plist>";
        let r = read(twice).unwrap();
        assert_ne!(r[1].key, r[2].key);
        // What isn't one says why.
        let why = |s: &str| read(s).unwrap_err();
        assert_eq!(why("<html/>"), "It isn't an XML property list");
        assert_eq!(
            why("<plist><dict>\n<key>a</key></dict></plist>"),
            "The key 'a' has no value (line 2)"
        );
    }

    /// Each edit changes its own lines, and no others.
    #[test]
    fn values_and_keys_are_written_in_place() {
        let one = |a: OutlineAct, new: &str| {
            let (out, _) = act(FILE, a);
            let (added, _) = changed(FILE, &out);
            assert_eq!(added, [new]);
        };
        one(set(1, 0, "Title <1>"), "<key>Title &lt;1&gt;</key>");
        one(set(1, 2, "C < D"), "<string>C &lt; D</string>");
        one(set(3, 2, "7"), "<integer>7</integer> <!-- small -->");
        one(set(3, 2, "7.5"), "<real>7.5</real> <!-- small -->");
        one(set(5, 2, "NO"), "<key>On</key><false/>");
        one(
            set(7, 2, "2026-02-01 10:00"),
            "<date>2026-02-01T10:00:00Z</date>",
        );
        let (out, _) = act(FILE, set(8, 2, "00 ff"));
        assert_eq!(rows(&out)[8], "1 Bytes|Data|<00ff> (2 bytes)");
        let refused = |a: OutlineAct| (contribution().act)(FILE, &a).unwrap_err();
        assert_eq!(refused(set(3, 2, "one")), "That isn't a number");
        assert_eq!(refused(set(1, 0, "On")), "There's another 'On' here");
        assert!(refused(set(7, 2, "2026-02-30")).starts_with("A date looks like"));
        assert!(refused(set(8, 2, "0")).starts_with("Data is bytes"));
    }

    /// A string of more lines is edited on one, and gets them back.
    #[test]
    fn lines_in_a_string_survive_editing() {
        let text = "<plist><string>a\nb</string></plist>";
        let own = (contribution().text)(text, 0, 2).unwrap();
        assert_eq!(own, "a\u{21b5}b");
        let (out, _) = act(text, set(0, 2, "a\u{21b5}b\u{21b5}c"));
        assert_eq!(
            plist::from_xml(&out).unwrap(),
            Value::String("a\nb\nc".into())
        );
        // One that has the sign itself can't be told apart.
        let both = "<plist><string>a\nb\u{21b5}</string></plist>";
        assert_eq!(read(both).unwrap()[0].cells[2].editor, Editor::Fixed);
        let sign = "<plist><string>b\u{21b5}</string></plist>";
        let (out, _) = act(sign, set(0, 2, "c\u{21b5}"));
        assert_eq!(
            plist::from_xml(&out).unwrap(),
            Value::String("c\u{21b5}".into())
        );
    }

    #[test]
    fn types_change_keeping_what_they_can() {
        let to = |row, kind: &str| rows(&act(FILE, set(row, 1, kind)).0);
        assert_eq!(to(3, "String")[3], "2 Item 0|String|1");
        assert_eq!(to(3, "Boolean")[3], "2 Item 0|Boolean|YES");
        assert_eq!(to(5, "Number")[5], "1 On|Number|1");
        assert_eq!(to(7, "String")[7], "1 When|String|2026-01-31T09:30:00Z");
        assert_eq!(
            to(2, "Dictionary")[2..5],
            [
                "1 Sizes|Dictionary|(2 items)",
                "2 New item|Number|1",
                "2 New item - 2|Number|2.5"
            ]
        );
        assert_eq!(to(0, "Array")[1], "1 Item 0|String|A & B");
        assert_eq!(to(2, "String")[2], "1 Sizes|String|");
        assert_eq!(
            to(1, "Date")[1].len(),
            "1 Name|Date|2026-01-31T09:30:00Z".len()
        );
        for kind in TYPES {
            (0..9).for_each(|r| {
                to(r, kind);
            });
        }
    }

    #[test]
    fn items_are_added_where_asked() {
        let add = |row, inside| act(FILE, OutlineAct::Add { row, inside });
        let (out, at) = add(1, false);
        assert_eq!((rows(&out)[2].as_str(), at), ("1 New item|String|", 2));
        assert!(out.contains("\n  <key>New item</key>\n  <string></string>\n  <key>Sizes"));
        // After an array: past what's in it. Again: another name.
        let (out, at) = act(
            &out,
            OutlineAct::Add {
                row: 3,
                inside: false,
            },
        );
        assert_eq!((rows(&out)[6].as_str(), at), ("1 New item - 2|String|", 6));
        let (out, at) = add(2, true);
        assert_eq!((rows(&out)[3].as_str(), at), ("2 Item 0|String|", 3));
        assert!(out.contains("<array>\n    <string></string>\n    <integer>"));
        // Into one that's empty.
        let (out, at) = add(6, true);
        assert_eq!((rows(&out)[7].as_str(), at), ("2 New item|String|", 7));
        assert!(
            out.contains("  <dict>\n    <key>New item</key>\n    <string></string>\n  </dict>\n")
        );
        assert!(
            (contribution().act)(
                FILE,
                &OutlineAct::Add {
                    row: 0,
                    inside: false
                }
            )
            .is_err()
        );
    }

    #[test]
    fn items_are_removed_moved_and_duplicated() {
        let (out, at) = act(FILE, OutlineAct::Remove { row: 2 });
        assert_eq!((rows(&out).len(), at), (6, 2));
        assert!(out.contains("</string>\n  <key>On</key>"), "whole lines");
        let (_, at) = act(FILE, OutlineAct::Remove { row: 8 });
        assert_eq!(at, 7, "the one before");
        let (out, at) = act(FILE, OutlineAct::Move { row: 2, down: true });
        assert_eq!((rows(&out)[3].as_str(), at), ("1 Sizes|Array|(2 items)", 3));
        let (back, at) = act(
            &out,
            OutlineAct::Move {
                row: 3,
                down: false,
            },
        );
        assert_eq!((back.as_str(), at), (FILE, 2), "and back");
        assert!(
            (contribution().act)(
                FILE,
                &OutlineAct::Move {
                    row: 1,
                    down: false
                }
            )
            .is_err()
        );
        let (out, at) = act(FILE, OutlineAct::Duplicate { row: 2 });
        assert_eq!(at, 5);
        assert_eq!(rows(&out)[5], "1 Sizes - 2|Array|(2 items)");
        assert_eq!(out.matches("<!-- small -->").count(), 2);
    }

    #[test]
    fn items_are_copied_and_pasted() {
        let copy = (contribution().copy)(FILE, 2).unwrap();
        assert!(
            copy.starts_with("<key>Sizes</key>\n<array>\n  <integer>"),
            "{copy}"
        );
        let paste = |row, inside, text: &str| {
            let text = text.into();
            act(FILE, OutlineAct::Paste { row, inside, text })
        };
        let (out, at) = paste(6, true, &copy);
        assert_eq!(at, 7);
        assert_eq!(
            rows(&out)[7..10],
            [
                "2 Sizes|Array|(2 items)",
                "3 Item 0|Number|1",
                "3 Item 1|Number|2.5"
            ]
        );
        // Into an array: without its key. Next to itself: another name.
        let (out, _) = paste(3, false, &copy);
        assert_eq!(rows(&out)[4], "2 Item 1|Array|(2 items)");
        let (out, _) = paste(1, false, &copy);
        assert_eq!(rows(&out)[2], "1 Sizes - 2|Array|(2 items)");
        // A whole property list, and any text.
        let (out, _) = paste(1, false, FILE);
        assert_eq!(rows(&out)[2], "1 New item|Dictionary|(6 items)");
        let (out, _) = paste(1, false, "a < b\n");
        assert_eq!(rows(&out)[2], "1 New item|String|a < b");
    }
}
