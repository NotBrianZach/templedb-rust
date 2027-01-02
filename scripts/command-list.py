#!/usr/bin/env python3
"""Refresh the table in docs/COMMANDS.md against the installed Python templedb.

    python3 scripts/command-list.py            rewrite the counts, add new commands
    python3 scripts/command-list.py --check    only compare the set of commands
    python3 scripts/command-list.py --json     rewrite what `admin schema` answers from

The command column and the two counts are measured here. "Called by", "Port",
"Proposal" and "Note" are written by hand and are kept as they are. A command
Python has gained is added with "?" as its proposal; one it has lost is reported
and left for a person to delete.

Only command names are read out of transcripts, never arguments. The live
database is opened read-only.
"""
import glob
import json
import os
import re
import shutil
import sqlite3
import subprocess
import sys
import time
from collections import Counter
from datetime import date, datetime, timezone
from multiprocessing import Pool
from pathlib import Path

DOC = Path(__file__).resolve().parent.parent / "docs" / "COMMANDS.md"
DB = Path.home() / ".local/share/templedb/templedb.sqlite"
COMMANDS_JSON = DOC.parent.parent / "crates/templedb-cli/src/commands.json"
BEGIN, END = "<!-- table: begin -->", "<!-- table: end -->"
DAYS = 30

# Run by the interpreter templedb itself runs on. A group that does something
# without a subcommand (`ai claude`) is a command too.
WALK = r"""
import argparse, json, sys
sys.argv = ['templedb']
import cli
from cli.core import cli as c
cli.register_all()
out = []
def walk(p, path):
    subs = [a for a in p._actions if isinstance(a, argparse._SubParsersAction)]
    if path and (not subs or (not subs[0].required and c.commands.get('.'.join(path)))):
        out.append(' '.join(path))
    for name, sub in (subs[0].choices.items() if subs else ()):
        walk(sub, path + [name])
walk(c.parser, [])
print(json.dumps(sorted(out)))
"""

# No indentation: `schema_cmd.rs` adds what the place in the output asks for.
DESCRIBE = r"""
import json, sys
sys.argv = ['templedb']
import cli
from cli.core import cli as c
from cli.commands.schema import _parser_to_schema
cli.register_all()
print(json.dumps(_parser_to_schema(c.parser, 'templedb'), indent=0))
"""

# The port's own sweep runs these against Python by the hundred. A minute that
# holds three of MARKERS is taken to be a sweep, and SWEPT is not counted in it.
MARKERS = {
    "file.where", "entity.paths", "vcs.show", "intent.show", "entity.trace",
    "doctor.history", "entity.explore", "intent.list", "entity.search",
    "search.files", "file.retype", "entity.dead-imports",
}
SWEPT = MARKERS | {
    "vcs.diff", "vcs.log", "vcs.branch", "source.revisions", "source.snapshot",
    "file.ls", "search.content", "project.show", "project.list", "summary",
    "admin.checkout-gc", "entity.observations", "entity.stats",
    "vcs.session.list", "intent.create", "intent.apply", "intent.cancel",
}


def in_python(code):
    launcher = shutil.which("templedb") or sys.exit("no templedb on PATH")
    text = Path(launcher).resolve().read_text()
    path = re.search(r"PYTHONPATH='([^']+)'", text)
    interpreter = re.search(r'^exec "([^"]+/python3[^"]*)"', text, re.M)
    if not path or not interpreter:
        sys.exit(f"{launcher} is not the launcher this script knows how to read")
    env = dict(os.environ, PYTHONPATH=path[1], PYTHONDONTWRITEBYTECODE="1")
    run = subprocess.run(
        [interpreter[1], "-c", code], env=env, capture_output=True, text=True
    )
    if run.returncode:
        sys.exit(run.stderr)
    return run.stdout


def named(line, commands):
    """The commands a piece of shell runs, longest match first."""
    for m in re.finditer(r"(?:^|[\s;&|(`/\"'])(?:templedb|tdb)[ \t]+", line):
        rest = line[m.end():m.end() + 300].split("\n")[0]
        rest = re.sub(r"^(?:(?:--json|-j|-C\s+\S+)\s+)*", "", rest)
        words = [w.strip("\"'`();,") for w in rest.split()[:6]]
        for n in range(len(words), 0, -1):
            if " ".join(words[:n]) in commands:
                yield " ".join(words[:n])
                break


def transcript(job):
    file, commands = job
    found = {}
    for line in open(file, errors="replace"):
        if "tool_use" not in line or not ("templedb" in line or "tdb" in line):
            continue
        try:
            content = (json.loads(line).get("message") or {}).get("content")
        except ValueError:
            continue
        for block in content if isinstance(content, list) else ():
            if block.get("type") != "tool_use":
                continue
            given = block.get("input") or {}
            if block["name"] == "Bash":
                shell = str(given.get("command", "")).replace("\\\n", " ")
            elif block["name"] == "mcp__templedb__templedb_cli":
                shell = "templedb " + str(given.get("command", "")).removeprefix("templedb ")
            else:
                continue
            # By id: a resumed session repeats its earlier lines.
            found[block["id"]] = list(named(shell, commands))
    return found


def in_transcripts(commands):
    since = time.time() - DAYS * 86400
    files = [
        f for f in glob.glob(str(Path.home() / ".claude/projects/**/*.jsonl"), recursive=True)
        if os.path.getmtime(f) > since
    ]
    calls = {}
    with Pool() as pool:
        for found in pool.imap_unordered(transcript, [(f, commands) for f in files], 4):
            calls.update(found)
    return Counter(c for made in calls.values() for c in made), len(files)


def in_log():
    db = sqlite3.connect(f"file:{DB}?mode=ro", uri=True)
    minutes = {}
    rows = db.execute("SELECT substr(started_at, 1, 16), command FROM command_invocations")
    for minute, command in rows:
        minutes.setdefault(minute, []).append(command)
    count = Counter()
    for made in minutes.values():
        sweep = len(MARKERS & set(made)) >= 3
        count.update(c.replace(".", " ") for c in made if not (sweep and c in SWEPT))
    first = datetime.fromisoformat(min(minutes)).replace(tzinfo=timezone.utc)
    return count, (datetime.now(timezone.utc) - first).days


def main():
    if "--json" in sys.argv:
        COMMANDS_JSON.write_text(in_python(DESCRIBE))
        return
    text = DOC.read_text()
    head, rest = text.split(BEGIN)
    table, tail = rest.split(END)
    kept = {}
    for line in table.splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if line.startswith("| `"):
            kept[cells[0].strip("`")] = cells[3:]
    commands = json.loads(in_python(WALK).splitlines()[-1])
    new = [c for c in commands if c not in kept]
    gone = [c for c in kept if c not in commands]
    for c in new:
        print(f"new in Python: {c}")
    for c in gone:
        print(f"no longer in Python: {c}")
    if "--check" in sys.argv:
        print(f"{len(commands)} commands, {len(new)} new, {len(gone)} gone")
        sys.exit(1 if new or gone else 0)
    log, log_days = in_log()
    calls, files = in_transcripts(set(commands))
    lines = [
        BEGIN,
        f"Counted {date.today()}: {len(commands)} commands, {log_days} days of the"
        f" command log, {DAYS} days of transcripts ({files} files).",
        "",
        "| Command | Log | Transcripts | Called by | Port | Proposal | Note |",
        "|---|---|---|---|---|---|---|",
    ]
    for c in sorted(set(commands) | set(kept)):
        hand = " | ".join(kept.get(c, ["", "no", "?", ""]))
        lines.append(f"| `{c}` | {log[c] or ''} | {calls[c] or ''} | {hand} |")
    DOC.write_text(head + "\n".join(lines) + "\n" + END + tail)


if __name__ == "__main__":
    main()
