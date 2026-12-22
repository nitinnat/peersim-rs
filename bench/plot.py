"""Render a benchmark report for the README: plot.py BENCHMARK_JSON OUT_DIR"""

import json
import sys
from html import escape
from pathlib import Path

SANS = "-apple-system,BlinkMacSystemFont,Segoe UI,Helvetica,Arial,sans-serif"
THEMES = {
    "light": {"surface": "#ffffff", "ink": "#191919", "muted": "#666666", "axis": "#dddddd", "rust": "#f47230", "java": "#257de0"},
    "dark": {"surface": "#191919", "ink": "#efefef", "muted": "#9c9c9c", "axis": "#3a3a3a", "rust": "#e76624", "java": "#338ced"},
}
WORKLOADS = {"cd_basic": "Cycle-driven", "ed_basic": "Event-driven"}


def text(x, y, value, fill, size=14, extra=""):
    return f'<text x="{x}" y="{y}" fill="{fill}" font-size="{size}" {extra}>{escape(value)}</text>'


def bench_chart(report, theme):
    left, plot, right_edge = 200, 440, 720
    seconds = {(row["config"], row["engine"]): row["median_seconds"] for row in report["summary"]}
    nodes = report["parameters"]["nodes"]
    longest = max(seconds.values())
    body = [
        f'<rect width="{right_edge}" height="236" rx="8" fill="{theme["surface"]}"/>',
        text(24, 34, f"Median run time, {nodes:,} nodes", theme["ink"], 16, 'font-weight="600"'),
        text(24, 54, "Seconds including process startup. Lower is better.", theme["muted"], 13),
    ]
    for row, (config, name) in enumerate(WORKLOADS.items()):
        top = 78 + row * 78
        body.append(text(24, top + 30, name, theme["ink"], 14, 'font-weight="600"'))
        for i, engine in enumerate(("rust", "java")):
            value = seconds[config, engine]
            y, width = top + i * 26, max(value / longest * plot, 5)
            body += [
                text(left - 10, y + 16, "Rust" if engine == "rust" else "Java", theme["muted"], 13, 'text-anchor="end"'),
                f'<path d="M{left} {y}h{width - 4:.1f}a4 4 0 0 1 4 4v14a4 4 0 0 1 -4 4H{left}z" fill="{theme[engine]}"/>',
                text(f"{left + width + 8:.1f}", y + 16, f"{value:.2f} s", theme["ink"], 13),
            ]
    body.append(f'<path d="M{left} 70V212" stroke="{theme["axis"]}"/>')
    label = "; ".join(f"{WORKLOADS[c]} {e}: {v:.2f} s" for (c, e), v in seconds.items())
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {right_edge} 236" width="{right_edge}" height="236" '
            f'font-family="{SANS}" role="img" aria-label="{escape(label)}">{"".join(body)}</svg>\n')


if __name__ == "__main__":
    report = json.loads(Path(sys.argv[1]).read_text())
    for name, theme in THEMES.items():
        (Path(sys.argv[2]) / f"benchmark-{name}.svg").write_text(bench_chart(report, theme))
