//! `graph who-uses`: Python's `GraphCommands.who_uses`.

use crate::json;
use anyhow::{bail, Result};
use templedb_db::{Row, Store, Suggestion, Uses, Value};

/// An empty name is no name, as in Python, and then `--json` is ignored.
pub fn who_uses(store: &dyn Store, name: Option<&str>, as_json: bool) -> Result<()> {
    let Some(name) = name.filter(|n| !n.is_empty()) else {
        let (env_vars, secrets) = templedb_db::suggestions(store)?;
        print!(
            "{}",
            suggest(
                "graph who-uses — pass an env var or secret name to see which \
                 projects reference it.\n  Top env vars by cross-project usage:",
                &env_vars
            )
        );
        if !secrets.is_empty() {
            print!(
                "{}",
                suggest("Top secrets by cross-project usage:", &secrets)
            );
        }
        return Ok(());
    };
    let found = templedb_db::who_uses(store, name)?;
    if as_json {
        println!("{}", to_json(&found)?);
    } else if found.is_empty() {
        println!("'{name}' not found in any project");
    } else {
        print!("{}", text(name, &found)?);
    }
    Ok(())
}

fn text(name: &str, found: &[Uses]) -> Result<String> {
    let mut out = format!("\nWho uses '{name}':\n\n");
    for uses in found {
        let count = uses.rows.len();
        out += &format!("  {} ({count})\n", uses.category.replace('_', " "));
        // A dependency has none of these, so only their number is shown.
        let shown = ["var_name", "secret_name", "file_path"]
            .iter()
            .find_map(|c| uses.columns.iter().position(|have| have == c));
        if let Some(column) = shown {
            for row in uses.rows.iter().take(10) {
                let (slug, what) = (row.get_string(0)?, row.get_string(column)?);
                out += &format!("    {slug:<20} {what}\n");
            }
        }
        if count > 10 {
            out += &format!("    ... +{} more\n", count - 10);
        }
        out.push('\n');
    }
    Ok(out)
}

/// `json.dumps(found, indent=2)`.
fn to_json(found: &[Uses]) -> Result<String> {
    if found.is_empty() {
        return Ok("{}".to_string());
    }
    let mut categories = Vec::new();
    for uses in found {
        let mut rows = Vec::new();
        for row in &uses.rows {
            rows.push(format!("    {{\n{}\n    }}", fields(uses, row)?));
        }
        categories.push(format!(
            "  {}: [\n{}\n  ]",
            json::string(uses.category),
            rows.join(",\n")
        ));
    }
    Ok(format!("{{\n{}\n}}", categories.join(",\n")))
}

fn fields(uses: &Uses, row: &Row) -> Result<String> {
    let mut fields = Vec::new();
    for (i, column) in uses.columns.iter().enumerate() {
        let value = match row.value(i)? {
            Value::Null => "null".to_string(),
            Value::Text(s) => json::string(s),
            _ => bail!("{}.{column} holds neither text nor NULL", uses.category),
        };
        fields.push(format!("      {}: {value}", json::string(column)));
    }
    Ok(fields.join(",\n"))
}

fn suggest(header: &str, rows: &[Suggestion]) -> String {
    let usage = "  Usage: templedb graph who-uses <NAME>\n\n";
    if rows.is_empty() {
        return format!("\n{header}\n  (no candidates found)\n\n{usage}");
    }
    let longest = rows.iter().map(|r| r.name.chars().count()).max();
    let width = longest.unwrap_or(0).max("name".len());
    let mut out = format!(
        "\n{header}\n\n  {:<width$}  projects\n  {}  --------\n",
        "name",
        "-".repeat(width)
    );
    for r in rows {
        out += &format!("  {:<width$}  {:<8}\n", r.name, r.projects);
    }
    out + "\n" + usage
}
