//! `admin schema`: Python's `SchemaCommands.schema`.
//!
//! Python reads its own argument parser. `commands.json` is what it finds
//! there, written by `just commands-json` with one token group to a line and
//! no indentation. No line break can be inside a string, so the lines are
//! enough to cut a command out and to indent it.

use crate::{front, json};
use anyhow::Result;

const COMMANDS: &str = include_str!("commands.json");

/// A command in `commands.json`, children included.
struct Node<'a> {
    /// The last word of its command line.
    name: &'a str,
    /// From its `{` to its `}`.
    lines: &'a [&'a str],
    /// Where in `lines` its `"subcommands"` is.
    subcommands: usize,
    children: Vec<Node<'a>>,
}

/// An empty path lists every command that has no subcommands.
pub fn run(path: &[String]) -> Result<i32> {
    let lines: Vec<&str> = COMMANDS.lines().collect();
    let Some(out) = answer(&parse(&lines).0, path) else {
        eprintln!(
            "{{\"ok\": false, \"error\": \"NOT_FOUND\", \"message\": {}}}",
            json::string(&format!("Command not found: {}", path.join(" ")))
        );
        return Ok(1);
    };
    front::write_stdout(out.as_bytes())?;
    Ok(0)
}

fn answer(root: &Node, path: &[String]) -> Option<String> {
    let mut out = String::new();
    if path.is_empty() {
        let mut leaves = Vec::new();
        collect_leaves(root, &mut leaves);
        out.push_str("{\n  \"ok\": true,\n  \"commands\": [\n");
        for (i, leaf) in leaves.iter().enumerate() {
            // Without its empty "subcommands", and so without the comma before it.
            let last = leaf.subcommands - 1;
            let end = if i + 1 < leaves.len() { "}," } else { "}" };
            let mut shown = leaf.lines[..last].to_vec();
            shown.push(without_comma(leaf.lines[last]));
            shown.push(end);
            indent(&mut out, &shown, 2);
        }
        out.push_str("  ]\n}\n");
        return Some(out);
    }
    let mut node = root;
    for word in path {
        node = node.children.iter().find(|c| c.name == word)?;
    }
    let (close, shown) = node.lines.split_last()?;
    indent(&mut out, shown, 0);
    out.push_str(without_comma(close));
    out.push('\n');
    Some(out)
}

fn collect_leaves<'n, 'a>(node: &'n Node<'a>, leaves: &mut Vec<&'n Node<'a>>) {
    if node.children.is_empty() {
        leaves.push(node);
    }
    for child in &node.children {
        collect_leaves(child, leaves);
    }
}

/// The command whose `{` is the first line, and how many lines it has.
fn parse<'a>(lines: &'a [&'a str]) -> (Node<'a>, usize) {
    // `{`, "command", "help", "params", "subcommands", `}`.
    let command = without_comma(lines[1]).trim_matches('"');
    let name = command.rsplit(' ').next().unwrap_or(command);
    let subcommands = 3 + value_len(&lines[3..]);
    let mut at = subcommands + 1;
    let mut children = Vec::new();
    if opens(lines[subcommands]) {
        while !closes(lines[at]) {
            let (child, len) = parse(&lines[at..]);
            children.push(child);
            at += len;
        }
        at += 1;
    }
    let node = Node {
        name,
        lines: &lines[..=at],
        subcommands,
        children,
    };
    (node, at + 1)
}

/// How many lines the value that starts on the first one has.
fn value_len(lines: &[&str]) -> usize {
    let mut depth = 0;
    for (i, line) in lines.iter().enumerate() {
        depth += i32::from(opens(line)) - i32::from(closes(line));
        if depth == 0 {
            return i + 1;
        }
    }
    lines.len()
}

/// Two spaces for each bracket that is open, `depth` of them to begin with.
fn indent(out: &mut String, lines: &[&str], mut depth: usize) {
    for line in lines {
        depth -= usize::from(closes(line));
        out.extend(std::iter::repeat_n("  ", depth));
        out.push_str(line);
        out.push('\n');
        depth += usize::from(opens(line));
    }
}

/// A line that ends in a string ends in its quote.
fn opens(line: &str) -> bool {
    line.ends_with(['{', '['])
}

fn closes(line: &str) -> bool {
    line.starts_with(['}', ']'])
}

fn without_comma(line: &str) -> &str {
    line.strip_suffix(',').unwrap_or(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Brackets and commas in strings, a list for a default, and a command
    /// of one name at two depths.
    const SMALL: &str = r#"{
"command": "t",
"help": "",
"params": [],
"subcommands": [
{
"command": "t a",
"help": "x, [",
"params": [
{
"name": "}",
"default": [
"{",
"],"
]
}
],
"subcommands": []
},
{
"command": "t b",
"help": "",
"params": [],
"subcommands": [
{
"command": "t b a",
"help": "{",
"params": [],
"subcommands": []
}
]
}
]
}"#;

    fn small(path: &[&str]) -> Option<String> {
        let lines: Vec<&str> = SMALL.lines().collect();
        let (root, len) = parse(&lines);
        assert_eq!(len, lines.len());
        let path: Vec<String> = path.iter().map(|w| w.to_string()).collect();
        answer(&root, &path)
    }

    /// The expected text is `json.dumps(_, indent=2)` of the same command.
    #[test]
    fn a_command_is_cut_out_and_indented() {
        let b_a = "{\n  \"command\": \"t b a\",\n  \"help\": \"{\",\n  \
                   \"params\": [],\n  \"subcommands\": []\n}\n";
        assert_eq!(small(&["b", "a"]).as_deref(), Some(b_a));
        let a = small(&["a"]).expect("a command");
        assert!(
            a.contains(
                "\n      \"default\": [\n        \"{\",\n        \"],\"\n      ]\n    }\n  ],"
            ),
            "{a}"
        );
        for missing in [&["c"][..], &[""], &["b a"], &["b", "b"], &["a", "a"]] {
            assert_eq!(small(missing), None, "{missing:?}");
        }
    }

    #[test]
    fn without_a_path_only_the_leaves_are_listed() {
        let all = small(&[]).expect("a list");
        assert!(!all.contains("subcommands") && !all.contains("\"t b\""));
        assert!(
            all.ends_with(
                "      ]\n    },\n    {\n      \"command\": \"t b a\",\n      \"help\": \"{\",\n      \
                 \"params\": []\n    }\n  ]\n}\n"
            ),
            "{all}"
        );
    }

    /// Every line of the file belongs to a command that can be asked for.
    #[test]
    fn the_embedded_file_is_read_to_its_end() {
        let lines: Vec<&str> = COMMANDS.lines().collect();
        let (root, len) = parse(&lines);
        assert_eq!(len, lines.len());
        let mut leaves = Vec::new();
        collect_leaves(&root, &mut leaves);
        assert!(leaves.len() > 300, "{} commands", leaves.len());
    }
}
