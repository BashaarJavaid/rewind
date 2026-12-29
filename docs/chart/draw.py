#!/usr/bin/env python3
"""Draws the README's chart, light.svg and dark.svg beside this file, and prints the README's block for it.

    docs/chart/draw.py

Every number is read from the table `metal fair` of MEASUREMENTS.md; if a row is not there exactly once, or not as
expected, it stops and writes nothing.
"""

import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
HEADER = "| Length |  | Machines | Runs | Inputs a second | Times stock | The first 600 inputs, s | Times stock |"
NUMBER = r"(\d+\.\d)"
RANGE = rf"{NUMBER} \({NUMBER} to {NUMBER}\)"

# The row's name and machines in the table, our label for it, and its colour.
GROUPS = [
    ("Like for like: both through the SDK, control node and worker", [
        ("stock Virtax, 8/28", "", "Stock Virtax, 8 at a time", "stock"),
        ("rewind through the worker, release", "1", "Rewind, 1 machine", "main"),
    ]),
    ("The same path with more machines", [
        ("rewind through the worker, release", "4", "Rewind, 4 machines", "other"),
    ]),
    ("Standalone VMM: no worker, input through shared memory", [
        ("rewind, release", "1", "Release, 1 machine", "other"),
        ("rewind, copy-back", "1", "Copy-back, 1 machine", "other"),
    ]),
]

THEMES = {
    "light": {"card": "#ffffff", "edge": "#d1d9e0", "ink": "#1f2328", "soft": "#59636e", "axis": "#818b98",
              "stock": "#818b98", "main": "#1757ac", "other": "#338ced"},
    "dark": {"card": "#0d1117", "edge": "#3d444d", "ink": "#f0f6fc", "soft": "#9198a1", "axis": "#656c76",
             "stock": "#7d8590", "main": "#84b9f3", "other": "#2370cd"},
}

WIDTH, LEFT, ZERO, SCALE, BAR = 760, 24, 236, 1.7, 22  # SCALE is pixels for one input a second


def read():
    """The rows of GROUPS as (label, colour, median, lowest, highest, times stock), in their groups."""
    text = (HERE.parents[1] / "MEASUREMENTS.md").read_text()
    blocks = re.findall(r"^<!-- metal fair -->\n(.*?)^<!-- end -->$", text, re.M | re.S)
    if len(blocks) != 1 or blocks[0].count(HEADER) != 1:
        sys.exit("MEASUREMENTS.md: the table `metal fair` is not there once, with the header expected")
    settings, table = blocks[0].split(HEADER)

    def row(name, machines):
        cells = f"| 30 s | {name} | {machines} | 3 | "
        found = re.findall(rf"^{re.escape(cells)}{RANGE} \| (?:(1)|{RANGE}) \|", table, re.M)
        if len(found) != 1:
            sys.exit(f"MEASUREMENTS.md, metal fair: {len(found)} rows for {cells!r}, not one")
        median, low, high, one, times = found[0][:5]
        return median, low, high, one or times

    groups = [(head, [(label, colour, *row(name, machines)) for name, machines, label, colour in rows])
              for head, rows in GROUPS]
    stock = groups[0][1][0][2]
    best = max(re.findall(rf"^\| \d+/\d+ \| 3 x 30 s \| {RANGE} \|", settings, re.M), key=lambda r: float(r[0]))
    if best[0] != stock:
        sys.exit(f"MEASUREMENTS.md, metal fair: stock is {stock} in the comparison, but {best[0]} at its best setting")
    for _, rows in groups:
        for label, _, median, low, high, times in rows:
            if not float(low) <= float(median) <= float(high):
                sys.exit(f"MEASUREMENTS.md, metal fair, {label}: {median} is not from {low} to {high}")
            if abs(float(median) / float(stock) - float(times)) > 0.06:
                sys.exit(f"MEASUREMENTS.md, metal fair, {label}: {times} is not {median} / {stock}")
    return groups


def draw(groups, c):
    out = []

    def text(x, y, size, colour, words, more=""):
        out.append(f'<text x="{x:g}" y="{y:g}" font-size="{size}" fill="{c[colour]}"{more}>{words}</text>')

    bold = ' font-weight="600"'
    text(LEFT, 36, 18, "ink", title(groups), bold)
    text(LEFT, 60, 14, "soft", "Valkey on AMD bare metal. Median of three runs; the thin mark is lowest to highest.")
    y = 76
    for head, rows in groups:
        y += 24
        text(LEFT, y, 14, "soft", head)
        y += 10
        top = y
        for label, colour, median, low, high, times in rows:
            end, middle = ZERO + float(median) * SCALE, y + 4 + BAR / 2
            main = bold if colour == "main" else ""
            text(LEFT, middle + 5, 15, "ink", label, main)
            out.append(f'<path d="M{ZERO} {y + 4}H{end - 4:.1f}q4 0 4 4v{BAR - 8}q0 4 -4 4H{ZERO}z" fill="{c[colour]}"/>')
            a, b = ZERO + float(low) * SCALE, ZERO + float(high) * SCALE
            for stroke, wide in ((c["card"], 4), (c["ink"], 1.5)):
                out.append(f'<path d="M{a:.1f} {middle - 5:g}v10M{a:.1f} {middle:g}H{b:.1f}M{b:.1f} {middle - 5:g}v10" '
                           f'stroke="{stroke}" stroke-width="{wide}" fill="none"/>')
            ratio = "the reference, at its best setting" if colour == "stock" else f"{times} times stock"
            text(b + 9, middle + 5, 15, "ink", f'<tspan font-weight="600">{median}</tspan>'
                 f'<tspan dx="8" fill="{c["ink" if main else "soft"]}"{main}>{ratio}</tspan>')
            y += BAR + 8
        out.append(f'<path d="M{ZERO - .5} {top}V{y}" stroke="{c["axis"]}"/>')
        y += 4
    y += 24
    text(LEFT, y, 13, "soft", "AWS c6a.metal, 2026-12-29, 30 s runs, coverage steering off; stock slows within a run, so the")
    text(LEFT, y + 18, 13, "soft", "ratio grows with run length. MEASUREMENTS.md section 3.")
    height = y + 36
    return "\n".join([
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height}" viewBox="0 0 {WIDTH} {height}" '
        'role="img" font-family="system-ui, -apple-system, \'Segoe UI\', \'Noto Sans\', Helvetica, Arial, sans-serif">',
        f"<title>{title(groups)}</title>",
        f'<rect x=".5" y=".5" width="{WIDTH - 1}" height="{height - 1}" rx="6" fill="{c["card"]}" stroke="{c["edge"]}"/>',
        *out, "</svg>", ""])


def title(groups):
    return f"One rewound machine: {groups[0][1][1][5]} times stock's inputs a second over 30 s"


def block(groups):
    """The README's lines, whose text for those who do not see the picture has the same numbers."""
    (stock, one), (four,), (release, copy) = (rows for _, rows in groups)

    def said(row):
        return f"{row[2]} ({row[5]} times stock)"

    alt = (f"Bar chart, inputs a second on Valkey over 30 s on bare metal, medians of three runs. Stock Virtax at its best "
           f"setting, 8 at a time: {stock[2]}. Rewind through the worker, one machine, like for like: {said(one)}; four "
           f"machines: {said(four)}. Standalone with no worker, one machine: release {said(release)}, copy-back {said(copy)}.")
    return "\n".join([
        "<picture>",
        '  <source media="(prefers-color-scheme: dark)" srcset="docs/chart/dark.svg">',
        f'  <img src="docs/chart/light.svg" width="{WIDTH}" alt="{alt}">',
        "</picture> <!-- number: MEASUREMENTS.md §3 metal fair, 30 s; drawn from there by docs/chart/draw.py -->"])


if __name__ == "__main__":
    groups = read()
    for name, colours in THEMES.items():
        (HERE / f"{name}.svg").write_text(draw(groups, colours))
    print(block(groups))
