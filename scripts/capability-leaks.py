#!/usr/bin/env python3
"""Fails the build when a capability leaks out of its own file or folder.

A capability is one kind of thing an app can do: a node type, an effect, a
layer kind. It lives in its home; the few files that may name it besides are
the app's interface (`wiring`). Any other source file that names one is a leak.

The leaks an app already had are listed under [exempt] in capability-leaks.toml
and pass. That list only shrinks: an entry that no longer leaks has to go
(--tidy does it), and a new one is refused. [agreed] is for a leak Georg said
yes to, with the reason.

    capability-leaks.py            check
    capability-leaks.py --tidy     take out exemptions that are no longer needed
    capability-leaks.py --start    write [exempt] from today's leaks, once

The master is devsecops-base/scripts/capability-leaks.py. Each app has a copy;
change the master and copy it, never a copy. Python 3.11, standard library.
Rule: guidance design/capabilities.md.
"""

import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path

CONFIG = "capability-leaks.toml"
MARK = "[exempt]"
SOURCE = {".rs", ".ts", ".tsx", ".js", ".jsx", ".py", ".wgsl", ".glsl"}
TEST = re.compile(
    r"(^|/)(tests?|__tests__|examples|fixtures|benches|bench|gen)/"
    r"|(^|[/_.-])tests?\.\w+$|[._]spec\.\w+$|(^|/)test_[^/]*$|\.d\.ts$|(^|/)conftest\.py$"
)
# A string is kept and a comment dropped, whichever starts first.
C_LIKE = re.compile(
    r'(?P<text>"(?:\\.|[^"\\])*"|`(?:\\.|[^`\\])*`|\'(?:\\.|[^\'\\\n])*\')|//[^\n]*|/\*.*?\*/',
    re.DOTALL,
)
# In Rust a lone ' is a lifetime, so only a one-character literal is a string.
RUST = re.compile(
    r'(?P<text>"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\\n])\')|//[^\n]*|/\*.*?\*/', re.DOTALL
)
PYTHON = re.compile(
    r'(?P<doc>^[ \t]*(?:"""(?:\\.|[^\\])*?"""|\'\'\'(?:\\.|[^\\])*?\'\'\'))'
    r'|(?P<text>"""(?:\\.|[^\\])*?"""|"(?:\\.|[^"\\\n])*"|\'(?:\\.|[^\'\\\n])*\')|#[^\n]*',
    re.DOTALL | re.MULTILINE,
)
RUST_TESTS = re.compile(
    r"^#\[cfg\(test\)\]\s*mod \w+ \{.*?^\}", re.DOTALL | re.MULTILINE
)


def code(path, text):
    """`text` without comments, and without Rust's tests inside the file."""
    if path.endswith(".rs"):
        text = RUST_TESTS.sub("", text)
    pattern = (
        PYTHON if path.endswith(".py") else RUST if path.endswith(".rs") else C_LIKE
    )
    return pattern.sub(lambda m: m.group("text") or " ", text)


def words(name):
    """The words of a name in any spelling: hexNoise, HEX_NOISE, hex-noise."""
    name = re.sub(r"([a-z0-9])([A-Z])", r"\1 \2", name)
    name = re.sub(r"([A-Z])([A-Z][a-z])", r"\1 \2", name)
    return [w.lower() for w in re.split(r"[^A-Za-z0-9]+", name) if w]


def spelled(text):
    """Every identifier of `text` as its words, once: `-hex-noise-type- -paper-`."""
    return " ".join(
        {f"-{'-'.join(words(w))}-" for w in set(re.findall(r"[A-Za-z0-9_-]+", text))}
    )


def finder(name, quoted):
    """Says whether a file names `name`, in any spelling and inside a longer
    name. `quoted` is for an everyday word (paper, mesh), which only counts as
    a string of its own or a Rust variant (`Kind::Paper`)."""
    parts = words(name)
    if quoted:
        alone = re.compile(
            r"""(["'`])""" + "[-_ ]?".join(map(re.escape, parts)) + r"\1", re.IGNORECASE
        )
        variant = re.compile(
            r"\b[A-Z]\w*::" + "".join(p[:1].upper() + p[1:] for p in parts) + r"\b"
        )
        return lambda file: any(p.search(file["text"]) for p in (alone, variant))
    forms = {
        f"-{joined}{s}-"
        for joined in ("-".join(parts), "".join(parts))
        for s in ("", "s")
    }
    return lambda file: any(form in file["words"] for form in forms)


def matcher(pattern, name=None):
    """A path pattern: * within a folder, ** across them, {id} the name in any
    spelling."""
    out = ""
    for part in re.split(r"(\*\*/?|\*|\{id\})", pattern):
        if part.startswith("**"):
            out += ".*"
        elif part == "*":
            out += "[^/]*"
        elif part == "{id}":
            out += (
                r"(?P<id>[^/]+?)"
                if name is None
                else "[-_]?".join(map(re.escape, words(name)))
            )
        else:
            out += re.escape(part)
    return re.compile(out + "$", re.IGNORECASE)


def git(*args):
    return subprocess.run(["git", *args], check=False, capture_output=True, text=True)


def sources(config):
    files = {}
    skip = [matcher(p) for p in config.get("skip", [])]
    listed = git("ls-files", "-z", "--cached", "--others", "--exclude-standard")
    if listed.returncode:
        sys.exit(f"capability-leaks: {listed.stderr.strip()}")
    for path in sorted(set(filter(None, listed.stdout.split("\0")))):
        file = Path(path)
        if (
            path == "scripts/capability-leaks.py"
            or file.suffix not in SOURCE
            or not file.is_file()
        ):
            continue
        if TEST.search(path) or any(s.match(path) for s in skip):
            continue
        text = code(path, file.read_text(errors="replace"))
        files[path] = {"text": text, "words": spelled(text)}
    return files


def names(kind, files):
    """The capabilities of one [[kind]]: read from where they are declared, from
    the files of their home, or written out."""
    found = set(kind.get("names", []))
    if "declared" in kind:
        path, pattern = kind["declared"]["file"], kind["declared"]["pattern"]
        if path not in files:
            sys.exit(
                f"capability-leaks: {CONFIG} reads {kind['name']} from {path}, which isn't there"
            )
        got = {m.group(1) for m in re.finditer(pattern, files[path]["text"])}
        if not got:
            sys.exit(
                f"capability-leaks: no {kind['name']} found in {path}; has the pattern gone stale?"
            )
        found |= got
    if kind.get("from_files"):
        own = kind["from_files"]
        for pattern in map(matcher, kind["home"] if own is True else own):
            if "id" in pattern.groupindex:
                found |= {m.group("id") for m in map(pattern.match, files) if m}
    found = {"-".join(words(n)) for n in found if not n.startswith("_")}
    return sorted(found - set(kind.get("not", [])))


def leaks(config, files):
    """{capability: files that name it and shouldn't}, and how many were checked."""
    found, count = {}, 0
    for kind in config.get("kind", []):
        # Where a kind is declared may name it.
        declared = [kind["declared"]["file"]] if "declared" in kind else []
        wiring = [matcher(p) for p in kind.get("wiring", []) + declared]
        for name in names(kind, files):
            count += 1
            home = [matcher(p, name) for p in kind.get("home", [])]
            find = finder(name, name in kind.get("quoted", []))
            for path, file in files.items():
                if any(p.match(path) for p in home + wiring):
                    continue
                if find(file):
                    found.setdefault(name, set()).add(path)
    return found, count


def exempt_text(exempt):
    lines = [MARK]
    for name in sorted(exempt):
        if exempt[name]:
            lines.append(f"{json.dumps(name)} = [")
            lines += [f"    {json.dumps(path)}," for path in sorted(exempt[name])]
            lines.append("]")
    return "\n".join(lines) + "\n"


def write(exempt):
    file = Path(CONFIG)
    head = file.read_text().split("\n" + MARK)[0].rstrip("\n")
    file.write_text(head + "\n\n" + exempt_text(exempt))


def before():
    """The exemptions where this branch left main, or None where that can't be
    known (CI's shallow clone) or there was no list yet."""
    for main in ("origin/main", "main"):
        base = git("merge-base", "HEAD", main)
        if base.returncode == 0:
            old = git("show", f"{base.stdout.strip()}:{CONFIG}")
            return (
                pairs(tomllib.loads(old.stdout).get("exempt", {}))
                if old.returncode == 0
                else None
            )
    return None


def pairs(table):
    return {(name, path) for name, paths in table.items() for path in paths}


def main():
    config = tomllib.loads(Path(CONFIG).read_text())
    found, count = leaks(config, sources(config))
    now = pairs(found)

    if "--start" in sys.argv:
        if config.get("exempt"):
            sys.exit(
                "capability-leaks: there is a list already; it only shrinks (--tidy)"
            )
        write(found)
        print(f"capability-leaks: {len(now)} leaks of {count} capabilities exempted")
        return
    exempt = pairs(config.get("exempt", {}))
    if "--tidy" in sys.argv:
        kept = {}
        for name, path in exempt & now:
            kept.setdefault(name, set()).add(path)
        write(kept)
        print(
            f"capability-leaks: {len(exempt - now)} exemptions taken out, {len(exempt & now)} left"
        )
        return

    agreed = {tuple(key.split(" in ", 1)) for key in config.get("agreed", {})}
    new = now - exempt - agreed
    old = before()
    grown = set() if old is None else exempt - old
    for name, path in sorted(new):
        print(f"  {path} names {name!r}, which lives elsewhere")
    for name, path in sorted(grown):
        print(
            f"  {CONFIG}: a new exemption, {name!r} in {path}; that list only shrinks"
        )
    for name, path in sorted(exempt - now):
        print(
            f"  {CONFIG}: {path} no longer names {name!r}; run scripts/capability-leaks.py --tidy"
        )
    if new or grown:
        print(
            "\nA capability belongs in its own file or folder. If the interface can't do what it\n"
            "needs, stop and say what is missing; don't wire it in by hand or add an exemption.\n"
            f"An everyday word that isn't the capability: list it under `quoted` in {CONFIG}."
        )
    if new or grown or exempt - now:
        sys.exit(1)
    print(
        f"capability-leaks: {count} capabilities, no new leaks, {len(exempt)} old ones exempt"
    )


if __name__ == "__main__":
    main()
