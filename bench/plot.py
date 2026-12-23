"""Render benchmark reports for the README: plot.py OUT_DIR LABEL=BENCHMARK_JSON..., oldest first"""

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


def bench_chart(reports, theme):
    left, plot, right_edge = 260, 380, 720
    latest = list(reports.values())[-1]
    if len({report["parameters"]["nodes"] for report in reports.values()}) > 1:
        raise SystemExit("The reports have different numbers of nodes")
    seconds = {
        (config, label): next(row["median_seconds"] for row in report["summary"] if (row["config"], row["engine"]) == (config, engine))
        for config in WORKLOADS
        for label, report, engine in [("Java", latest, "java"), *((label, report, "rust") for label, report in reports.items())]
    }
    longest = max(seconds.values())
    labels = ["Java", *reports]
    group = len(labels) * 26 + 24
    height = 72 + len(WORKLOADS) * group
    body = [
        f'<rect width="{right_edge}" height="{height}" rx="8" fill="{theme["surface"]}"/>',
        text(24, 34, f"Median run time, {latest['parameters']['nodes']:,} nodes", theme["ink"], 16, 'font-weight="600"'),
        text(24, 54, "Seconds including process startup. Lower is better.", theme["muted"], 13),
    ]
    for row, (config, name) in enumerate(WORKLOADS.items()):
        top = 78 + row * group
        body.append(text(24, top + 16, name, theme["ink"], 14, 'font-weight="600"'))
        for i, label in enumerate(labels):
            value = seconds[config, label]
            y, width = top + i * 26, max(value / longest * plot, 5)
            fill = theme["java" if label == "Java" else "rust"]
            opacity = 1 if label in ("Java", labels[-1]) else 0.5
            body += [
                text(left - 10, y + 16, label, theme["muted"], 13, 'text-anchor="end"'),
                f'<path d="M{left} {y}h{width - 4:.1f}a4 4 0 0 1 4 4v14a4 4 0 0 1 -4 4H{left}z" fill="{fill}" fill-opacity="{opacity}"/>',
                text(f"{left + width + 8:.1f}", y + 16, f"{value:.2f} s", theme["ink"], 13),
            ]
    body.append(f'<path d="M{left} 70V{height - 22}" stroke="{theme["axis"]}"/>')
    label = "; ".join(f"{WORKLOADS[c]} {e}: {v:.2f} s" for (c, e), v in seconds.items())
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {right_edge} {height}" width="{right_edge}" height="{height}" '
            f'font-family="{SANS}" role="img" aria-label="{escape(label)}">{"".join(body)}</svg>\n')


if __name__ == "__main__":
    reports = {label: json.loads(Path(path).read_text()) for label, path in (arg.split("=", 1) for arg in sys.argv[2:])}
    for name, theme in THEMES.items():
        (Path(sys.argv[1]) / f"benchmark-{name}.svg").write_text(bench_chart(reports, theme))
