//! Draws columns of a results file as an SVG line chart.

use peersim_core::results;
use peersim_core::Value;
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt::Write;
use std::path::{Path, PathBuf};

const USAGE: &str = "usage: peersim-plot [--y COLUMN[,COLUMN ...]] [--x COLUMN] [--log] \
[--where COLUMN=VALUE ...] [--out FILE.svg] <results>

Draws columns of a file written with --results, by default against the time and to a file next to
it. Runs that differ only in the experiment or in random.seed are averaged. If their times differ,
as they do for the FINAL rows of event-driven runs, the rows that follow each other without a second
one of any run are one point, at the last of their times. A FINAL row at the time of another row of
its run is left out. Against another column, such as a parameter of a sweep, it draws the last values
of each run, those of the FINAL rows if there are any.

A column of lists, such as one with a value per node, is drawn against the position in the list, which
counts from 0, also for the end of each run. For another time use --where time=TIME.

  --y      the columns to draw, by default min, average and max or the first one
  --x      the column of the horizontal axis, by default time
  --log    a logarithmic vertical axis
  --where  uses only these rows, as in --where control=control.avgo
  --out    the file to write";

const COLORS: [&str; 8] = [
    "#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647",
];
const WIDTH: f64 = 760.0;
const HEIGHT: f64 = 440.0;
const LEFT: f64 = 76.0;
const TOP: f64 = 64.0;
const BOTTOM: f64 = 384.0;

const POSITION: &str = "position in the list";

type Row = Vec<(String, Value)>;

#[derive(Default)]
struct Options {
    x: Option<String>,
    y: Vec<String>,
    log: bool,
    filters: Vec<(String, String)>,
    out: Option<PathBuf>,
    input: PathBuf,
}

struct Series {
    label: String,
    points: Vec<(f64, f64)>,
}

struct Chart {
    title: String,
    subtitle: String,
    x: String,
    log: bool,
    series: Vec<Series>,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Options, Box<dyn Error>> {
    let mut options = Options::default();
    let mut input = None;
    let mut args = args;
    while let Some(arg) = args.next() {
        if arg == "--log" {
            options.log = true;
            continue;
        }
        if !arg.starts_with("--") {
            if input.replace(arg).is_some() {
                return Err("only one results file can be drawn".into());
            }
            continue;
        }
        let (name, value) = match arg.split_once('=') {
            Some((name, value)) => (name.to_string(), Some(value.to_string())),
            None => (arg, None),
        };
        if !["--x", "--y", "--where", "--out"].contains(&name.as_str()) {
            return Err(format!("unknown option {name}").into());
        }
        let value = value.or_else(|| args.next()).ok_or_else(|| format!("{name} needs a value"))?;
        match name.as_str() {
            "--x" => options.x = Some(value),
            "--y" => options.y.extend(value.split(',').map(String::from)),
            "--where" => {
                let (column, value) = value.split_once('=').ok_or("--where needs COLUMN=VALUE")?;
                options.filters.push((column.into(), value.into()));
            }
            _ => options.out = Some(value.into()),
        }
    }
    options.input = input.ok_or("no results file given")?.into();
    Ok(options)
}

fn get<'a>(row: &'a Row, column: &str) -> Option<&'a Value> {
    row.iter().find(|(name, _)| name == column).map(|(_, value)| value)
}

fn text(row: &Row, column: &str) -> String {
    get(row, column).map_or(String::new(), Value::to_string)
}

fn number(row: &Row, column: &str) -> Option<f64> {
    get(row, column)?.as_f64()
}

fn is_final(row: &Row) -> bool {
    get(row, "final") == Some(&Value::Int(1))
}

/// The columns that the control of this row reported.
fn reported(row: &Row) -> impl Iterator<Item = (&str, &Value)> {
    let columns = row.iter().skip_while(|(name, _)| name != "control").skip(1);
    columns.filter(|(name, _)| name != "final").map(|(name, value)| (name.as_str(), value))
}

/// Rows with one number of each list, and its position.
fn elements(rows: &[Row], y: &[String]) -> Vec<Row> {
    let mut elements = Vec::new();
    for row in rows {
        let lists: Vec<_> = y
            .iter()
            .filter_map(|name| match get(row, name) {
                Some(Value::List(values)) => Some((name, values)),
                _ => None,
            })
            .collect();
        let leading: Row =
            row.iter().filter(|(_, value)| !matches!(value, Value::List(_))).cloned().collect();
        for i in 0..lists.iter().map(|(_, values)| values.len()).max().unwrap_or(0) {
            let mut element = leading.clone();
            element.push((POSITION.into(), i.into()));
            let values = lists.iter().filter_map(|(name, values)| Some(((*name).clone(), values.get(i)?.clone())));
            element.extend(values);
            elements.push(element);
        }
    }
    elements
}

/// The time to draw each time of these rows at. Runs that differ only in the seed rarely end at the
/// same time, so times that no run has two of are taken as one, the last of them. The keys are bits.
fn shared_times(rows: &[&Row], run: impl Fn(&Row) -> Vec<String>) -> HashMap<u64, f64> {
    let mut by_time: Vec<(f64, HashSet<Vec<String>>)> = Vec::new();
    let mut times: Vec<_> = rows.iter().filter_map(|row| Some((number(row, "time")?, run(row)))).collect();
    times.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (time, run) in times {
        match by_time.last_mut().filter(|(last, _)| *last == time) {
            Some((_, runs)) => {
                runs.insert(run);
            }
            None => by_time.push((time, HashSet::from([run]))),
        }
    }
    let mut shared = HashMap::new();
    let (mut last, mut seen) = (f64::NAN, HashSet::new());
    for (time, runs) in by_time.into_iter().rev() {
        if last.is_nan() || !seen.is_disjoint(&runs) {
            last = time;
            seen.clear();
        }
        seen.extend(runs);
        shared.insert(time.to_bits(), last);
    }
    shared
}

fn chart(options: &Options, mut rows: Vec<Row>) -> Result<Chart, Box<dyn Error>> {
    let params: Vec<String> = rows.first().map_or(Vec::new(), |row| {
        let names = row.iter().map(|(name, _)| name.clone());
        names.skip(1).take_while(|name| name != "time").collect()
    });
    rows.retain(|row| {
        options.filters.iter().all(|(column, value)| {
            get(row, column).is_some_and(|cell| *cell == Value::parse(value) || cell.to_string() == *value)
        })
    });
    let is_list = |row: &Row, y: &str| matches!(get(row, y), Some(Value::List(_)));
    let shown = |row: &Row, y: &str| is_list(row, y) || number(row, y).is_some();
    let control = rows
        .iter()
        .find(|row| reported(row).next().is_some() && options.y.iter().all(|y| shown(row, y)))
        .map(|row| text(row, "control"))
        .ok_or("no row has numbers in these columns")?;
    rows.retain(|row| text(row, "control") == control);

    let mut y = options.y.clone();
    if y.is_empty() && reported(&rows[0]).all(|(_, value)| value.as_f64().is_none()) {
        y.extend(reported(&rows[0]).find(|(name, _)| is_list(&rows[0], name)).map(|(name, _)| name.into()));
    }
    let lists = y.iter().filter(|y| rows.iter().any(|row| is_list(row, y))).count();
    if lists > 0 && lists < y.len() {
        return Err("columns of lists and of single numbers need a chart each".into());
    }
    if lists > 0 && options.x.is_some() {
        return Err(format!("{} has lists, which are drawn against the position in them without --x", y[0]).into());
    }
    // a FINAL row can have other columns than the rows before it
    rows.retain(|row| y.is_empty() || y.iter().any(|y| shown(row, y)));
    let x = if lists > 0 { POSITION } else { options.x.as_deref().unwrap_or("time") };
    let run = |row: &Row| {
        let names = std::iter::once("experiment").chain(params.iter().map(String::as_str));
        names.map(|name| text(row, name)).collect::<Vec<_>>()
    };
    if x == "time" {
        let before: HashSet<_> =
            rows.iter().filter(|row| !is_final(row)).map(|row| (run(row), text(row, "time"))).collect();
        rows.retain(|row| !is_final(row) || !before.contains(&(run(row), text(row, "time"))));
    } else {
        let end = |row: &Row| (is_final(row), number(row, "time"));
        let ends: HashMap<_, _> = rows.iter().map(|row| (run(row), end(row))).collect();
        rows.retain(|row| ends[&run(row)] == end(row));
    }
    if lists > 0 {
        rows = elements(&rows, &y);
    }
    let group = |row: &Row| {
        let names = params.iter().filter(|name| *name != x && *name != "random.seed");
        names.map(|name| format!("{name}={}", text(row, name))).collect::<Vec<_>>()
    };
    let mut groups: Vec<(Vec<String>, Vec<&Row>)> = Vec::new();
    let mut positions = HashMap::new();
    for row in &rows {
        let position = *positions.entry(group(row)).or_insert_with_key(|key| {
            groups.push((key.clone(), Vec::new()));
            groups.len() - 1
        });
        groups[position].1.push(row);
    }
    // a parameter with one value in all lines tells nothing
    let varies = |i: usize| groups.iter().any(|(key, _)| key[i] != groups[0].0[i]);

    if y.is_empty() {
        let has = |name: &&str| number(&rows[0], name).is_some();
        let range = ["min", "average", "max"];
        if groups.len() == 1 && range.iter().all(|name| has(name)) {
            y = range.map(String::from).to_vec();
        } else {
            let mut names = reported(&rows[0]).map(|(name, _)| name).filter(|name| *name != x);
            let first = Some("average").filter(has).or_else(|| names.find(has));
            y.push(first.ok_or("no row has numbers in these columns")?.to_string());
        }
    }

    let runs = |rows: &Vec<&Row>| rows.iter().map(|row| run(row)).collect::<HashSet<_>>();
    let averaged = groups.iter().map(|(_, rows)| {
        let mut per_x = HashMap::new();
        for run in runs(rows) {
            // runs with another value of the horizontal axis are not averaged with this one
            let key = params.iter().position(|name| name == x).map(|i| run[i + 1].clone());
            *per_x.entry(key).or_insert(0) += 1;
        }
        per_x.into_values().max().unwrap_or(0)
    });
    let averaged = averaged.max().unwrap_or(0);

    let mut series = Vec::new();
    for (key, rows) in &groups {
        let times = if x == "time" { shared_times(rows, run) } else { HashMap::new() };
        let place = |row: &Row| {
            let at = number(row, x)?;
            Some(times.get(&at.to_bits()).copied().unwrap_or(at))
        };
        for y in &y {
            let mut points: Vec<_> = rows
                .iter()
                .filter_map(|row| Some((place(row)?, number(row, y)?)))
                .filter(|(x, y)| x.is_finite() && y.is_finite())
                .collect();
            points.sort_by(|a, b| a.0.total_cmp(&b.0));
            let points: Vec<_> = points
                .chunk_by(|a, b| a.0 == b.0)
                .map(|same| (same[0].0, same.iter().map(|(_, y)| y).sum::<f64>() / same.len() as f64))
                .filter(|&(_, y)| !options.log || y > 0.0)
                .collect();
            let shown = key.iter().enumerate().filter(|(i, _)| varies(*i));
            let mut label: Vec<_> = shown.map(|(_, name)| name.as_str()).collect();
            if label.is_empty() || options.y.len() > 1 {
                label.insert(0, y);
            }
            if !points.is_empty() {
                series.push(Series { label: label.join(", "), points });
            }
        }
    }
    if series.is_empty() {
        let texts = rows.iter().filter_map(|row| get(row, x)).find(|value| value.as_f64().is_none());
        if let Some(value) = texts {
            return Err(format!("{x} has no numbers to draw against, but values such as {value}").into());
        }
        return Err(format!("nothing to draw for {} against {x}", y.join(", ")).into());
    }
    if series.len() > COLORS.len() {
        return Err(format!(
            "{} lines are too many to tell apart, use --where, --y or --x to draw at most {}",
            series.len(),
            COLORS.len()
        )
        .into());
    }
    let time = options.filters.iter().find(|(column, _)| column == "time");
    let end = time.map_or("at the end of the run".into(), |(_, time)| format!("at time {time}"));
    Ok(Chart {
        title: format!("{} of {control}", y.join(", ")),
        subtitle: match (x == "time", averaged > 1) {
            (true, false) => String::new(),
            (true, true) => format!("mean of up to {averaged} runs"),
            (false, false) => end,
            (false, true) => format!("{end}, mean of up to {averaged} runs"),
        },
        x: x.to_string(),
        log: options.log,
        series,
    })
}

/// The range of the axis and its ticks.
fn axis(values: impl Iterator<Item = f64> + Clone) -> (f64, f64, Vec<f64>) {
    let mut min = values.clone().fold(f64::INFINITY, f64::min);
    let mut max = values.fold(f64::NEG_INFINITY, f64::max);
    if min == max {
        let margin = if min == 0.0 { 1.0 } else { min.abs() / 2.0 };
        (min, max) = (min - margin, max + margin);
    }
    let rough = (max - min) / 5.0;
    let magnitude = 10f64.powf(rough.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].map(|m| m * magnitude).into_iter().find(|&s| s >= rough);
    let step = step.unwrap_or(rough);
    let ticks = (min / step).ceil() as i64..=(max / step).floor() as i64;
    (min, max, ticks.map(|i| i as f64 * step).collect())
}

fn tick_label(value: f64) -> String {
    let size = value.abs();
    if size != 0.0 && !(1e-4..1e7).contains(&size) {
        return format!("{value:e}");
    }
    // the ticks are products, which leaves digits such as 0.30000000000000004
    let rounded = format!("{value:.6}");
    rounded.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;")
}

fn svg(chart: &Chart) -> String {
    let longest = chart.series.iter().map(|s| s.label.chars().count()).max().unwrap_or(0);
    let legend = chart.series.len() > 1;
    let right = WIDTH - 24.0;
    let width = if legend { WIDTH + 24.0 + 7.0 * longest as f64 } else { WIDTH };
    let scale_y = |y: f64| if chart.log { y.log10() } else { y };
    let points = chart.series.iter().flat_map(|s| s.points.iter());
    let (x_min, x_max, x_ticks) = axis(points.clone().map(|p| p.0));
    let (mut y_min, mut y_max, mut y_ticks) = axis(points.map(|p| scale_y(p.1)));
    if chart.log {
        y_ticks = (y_min.floor() as i32..=y_max.ceil() as i32).map(f64::from).collect();
        (y_min, y_max) = (y_ticks[0], y_ticks[y_ticks.len() - 1]);
        let every = y_ticks.len().div_ceil(8);
        y_ticks = y_ticks.into_iter().step_by(every).collect();
    } else if let [first, second, ..] = y_ticks[..] {
        // whole steps, so that the axis starts and ends at a grid line
        let step = second - first;
        if y_min < first {
            y_ticks.insert(0, first - step);
        }
        if y_max > y_ticks[y_ticks.len() - 1] {
            y_ticks.push(y_ticks[y_ticks.len() - 1] + step);
        }
        (y_min, y_max) = (y_ticks[0], y_ticks[y_ticks.len() - 1]);
    }
    let px = |x: f64| LEFT + (x - x_min) / (x_max - x_min) * (right - LEFT);
    let py = |y: f64| BOTTOM - (y - y_min) / (y_max - y_min) * (BOTTOM - TOP);

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {HEIGHT}\" width=\"{width}\" \
         height=\"{HEIGHT}\" font-family=\"system-ui, sans-serif\" font-size=\"12\" fill=\"#666666\">\n\
         <rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>\n\
         <text x=\"24\" y=\"26\" font-size=\"15\" font-weight=\"600\" fill=\"#191919\">{}</text>\n\
         <text x=\"24\" y=\"44\">{}</text>\n",
        escape(&chart.title),
        escape(&chart.subtitle)
    );
    for tick in y_ticks {
        let y = py(tick);
        let label = tick_label(if chart.log { 10f64.powf(tick) } else { tick });
        let _ = writeln!(
            out,
            "<path d=\"M{LEFT} {y:.1}H{right}\" stroke=\"#e6e6e6\"/>\
             <text x=\"{}\" y=\"{:.1}\" text-anchor=\"end\">{label}</text>",
            LEFT - 8.0,
            y + 4.0
        );
    }
    for tick in x_ticks {
        let _ = writeln!(
            out,
            "<text x=\"{:.1}\" y=\"{}\" text-anchor=\"middle\">{}</text>",
            px(tick),
            BOTTOM + 20.0,
            tick_label(tick)
        );
    }
    let _ = writeln!(
        out,
        "<path d=\"M{LEFT} {BOTTOM}H{right}\" stroke=\"#9c9c9c\"/>\
         <text x=\"{:.1}\" y=\"{}\" text-anchor=\"middle\">{}</text>",
        (LEFT + right) / 2.0,
        BOTTOM + 42.0,
        escape(&chart.x)
    );
    for (i, (series, color)) in chart.series.iter().zip(COLORS).enumerate() {
        let points: Vec<_> =
            series.points.iter().map(|&(x, y)| (px(x), py(scale_y(y)))).collect();
        let line: Vec<_> = points.iter().map(|(x, y)| format!("{x:.1},{y:.1}")).collect();
        let _ = writeln!(
            out,
            "<polyline points=\"{}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2\" \
             stroke-linejoin=\"round\"/>",
            line.join(" ")
        );
        if points.len() <= 40 {
            for (x, y) in points {
                let _ = writeln!(
                    out,
                    "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"4\" fill=\"{color}\" stroke=\"#ffffff\"/>"
                );
            }
        }
        if legend {
            let y = TOP + 8.0 + 20.0 * i as f64;
            let _ = writeln!(
                out,
                "<path d=\"M{} {y}h16\" stroke=\"{color}\" stroke-width=\"3\"/>\
                 <text x=\"{}\" y=\"{}\" fill=\"#191919\">{}</text>",
                right + 12.0,
                right + 34.0,
                y + 4.0,
                escape(&series.label)
            );
        }
    }
    out + "</svg>\n"
}

fn draw(options: &Options) -> Result<PathBuf, Box<dyn Error>> {
    let chart = chart(options, results::read(&options.input)?)?;
    let out = options.out.clone().unwrap_or_else(|| Path::new(&options.input).with_extension("svg"));
    std::fs::write(&out, svg(&chart)).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    Ok(out)
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--help" | "-h") => return println!("{USAGE}"),
        Some("--version") => return println!("peersim-plot {}", env!("CARGO_PKG_VERSION")),
        _ => {}
    }
    let result = parse(std::env::args().skip(1)).map_err(|error| {
        eprintln!("peersim-plot: {error}\n{USAGE}");
        2
    });
    let result = result.and_then(|options| {
        draw(&options).map_err(|error| {
            eprintln!("peersim-plot: {error}");
            1
        })
    });
    match result {
        Ok(path) => println!("{}", path.display()),
        Err(code) => std::process::exit(code),
    }
}
