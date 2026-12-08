#!/usr/bin/env python3
"""Print the sizes `docs/ANALYSIS.md` quotes, and check the page against them.

That page opens with a map of the tree, crate by crate and file by file,
and the numbers in it were written by hand. They went stale in both
directions at once - one file was given four times its size and another a
quarter of it - which is worse than uniformly old, because a reader cannot
correct for it, and two of the figures had swapped which file is the
largest in the tree.

So the digits come from here. The prose stays on the page, in both
languages; `--check` says whether the digits still agree with the tree and
names every one that does not. The counting is `wc -l` over the `.rs`
files under a crate's `src/`, tests inside the files included, which is
what the page says it is.
"""

import re
import sys
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

CRATES = [
    "oxidelica-parser",
    "oxidelica-sim",
    "oxidelica-cli",
    "oxidelica-ide",
]

# The files the page names, by the label it names them with. A label is
# not a path: the page writes `mod.rs` for what the tree calls
# `flatten/mod.rs`, and the tree holds several files of that name.
NAMED = {
    "arrays.rs": "crates/oxidelica-parser/src/flatten/arrays.rs",
    "mod.rs": "crates/oxidelica-parser/src/flatten/mod.rs",
    "instantiate.rs": "crates/oxidelica-parser/src/flatten/instantiate.rs",
    "clocks.rs": "crates/oxidelica-parser/src/flatten/clocks.rs",
    "connections.rs": "crates/oxidelica-parser/src/flatten/connections.rs",
    "names.rs": "crates/oxidelica-parser/src/flatten/names.rs",
    "algorithms.rs": "crates/oxidelica-parser/src/flatten/algorithms.rs",
    "check.rs": "crates/oxidelica-parser/src/check.rs",
    "compile.rs": "crates/oxidelica-sim/src/compile.rs",
    "walk.rs": "crates/oxidelica-sim/src/walk.rs",
    "code.rs": "crates/oxidelica-sim/src/code.rs",
}

PAGES = ["docs/ANALYSIS.md", "docs/ANALYSIS.ru.md"]

# The patterns are written to read either language, because the two pages
# differ only in the words around the digits. A thousand is separated by
# an ordinary space, so a number is a run of digits and spaces ending in a
# digit.
NUMBER = re.compile(r"\d[\d ]*\d|\d")
# `oxidelica-sim (30 072 lines)`, and twice over on the line where the
# page puts the two small crates side by side.
CRATE_IN_PAGE = re.compile(r"(oxidelica-[a-z]+) +\(([\d ]+)")
# `    arrays.rs      (4073) - arrays expanded into scalars`
FILE_IN_PAGE = re.compile(r"^ +([a-z_]+\.rs) +\((\d+)\)")


def wc_l(path: Path) -> int:
    """Count as `wc -l` counts: newlines, not lines."""
    return path.read_bytes().count(b"\n")


def measure() -> dict[str, int]:
    """Every number the page quotes, taken from the tree."""
    taken = {}
    total = 0
    for crate in CRATES:
        source = ROOT / "crates" / crate / "src"
        if not source.is_dir():
            raise SystemExit(f"no such crate: {source}")
        size = sum(wc_l(found) for found in source.rglob("*.rs"))
        if size == 0:
            raise SystemExit(f"no .rs files under {source}")
        taken[crate] = size
        total += size
    taken["total"] = total
    for label, path in NAMED.items():
        whole = ROOT / path
        if not whole.is_file():
            raise SystemExit(f"the page names a file the tree has not got: {path}")
        taken[label] = wc_l(whole)
    return taken


def first_block(text: str) -> str:
    """The fenced block the map is written in, which is the page's first."""
    fenced = re.search(r"^```text\n(.*?)^```", text, re.MULTILINE | re.DOTALL)
    return fenced.group(1) if fenced else ""


def read_page(path: Path) -> dict[str, int]:
    """What one page claims, read from its opening and its map."""
    text = path.read_text(encoding="utf-8")
    claimed = {}
    # The total is the first number on the line that says what is being
    # counted, which both pages end with `src/`.
    for line in text.splitlines()[:40]:
        if "`src/`" in line:
            total = NUMBER.search(line)
            if total:
                claimed["total"] = int(total.group(0).replace(" ", ""))
            break
    block = first_block(text)
    for crate, size in CRATE_IN_PAGE.findall(block):
        claimed[crate] = int(size.replace(" ", ""))
    for line in block.splitlines():
        named = FILE_IN_PAGE.match(line)
        if named:
            claimed[named.group(1)] = int(named.group(2))
    return claimed


def check(taken: dict[str, int]) -> int:
    """Say which of the page's digits the tree no longer agrees with."""
    wrong = 0
    for page in PAGES:
        path = ROOT / page
        claimed = read_page(path)
        missing = [key for key in taken if key not in claimed]
        if missing:
            print(f"{page}: nothing claimed for {', '.join(sorted(missing))}")
            wrong += len(missing)
        for key, says in sorted(claimed.items()):
            if key not in taken:
                print(f"{page}: {key} is named but not measured here")
                wrong += 1
            elif says != taken[key]:
                print(f"{page}: {key} says {says}, the tree has {taken[key]}")
                wrong += 1
    if wrong:
        print(f"doc sizes: {wrong} wrong")
        return 1
    print("doc sizes: ok")
    return 0


def show(taken: dict[str, int]) -> int:
    """Print what the page should say, for the hand that updates it."""
    print(f"taken {date.today().isoformat()}")
    print(f"{'total':<20}{taken['total']:>6}")
    for crate in CRATES:
        print(f"{crate:<20}{taken[crate]:>6}")
    for label in NAMED:
        print(f"  {label:<18}{taken[label]:>6}")
    return 0


def main() -> int:
    taken = measure()
    if sys.argv[1:] == ["--check"]:
        return check(taken)
    if sys.argv[1:]:
        print(f"usage: {Path(sys.argv[0]).name} [--check]", file=sys.stderr)
        return 2
    return show(taken)


if __name__ == "__main__":
    sys.exit(main())
