//! Static SVG is useful even when the reader blocks scripts. The interactive
//! view reprojects the same frames, indexed by parent and absolute time.
use std::{fmt::Write, path::Path};
use velo_rt::{
    Frame,
    profiler::{INTERVAL, Mode, Report},
};

const TEMPLATE: &str = include_str!("flame.html");
const WIDTH: f64 = 1120.0;
const STEP: usize = 34;

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn elapsed(ns: f64) -> String {
    if ns < 1000.0 {
        format!("{ns:.0} ns")
    } else if ns < 1e6 {
        format!("{:.2} µs", ns / 1e3)
    } else if ns < 1e9 {
        format!("{:.2} ms", ns / 1e6)
    } else {
        format!("{:.3} s", ns / 1e9)
    }
}

fn clip(name: &str, width: f64) -> String {
    let n = ((width - 18.0) / 10.0) as usize;
    if n < 3 {
        return String::new();
    }
    if name.chars().count() <= n {
        return escape(name);
    }
    escape(&format!(
        "{}…",
        name.chars().take(n - 1).collect::<String>()
    ))
}

struct Placement {
    start: f64,
    next: f64,
    depth: usize,
}

pub(super) fn html(report: &Report, frames: &[Frame], source: &Path) -> Result<String, String> {
    let sample = report.mode == Mode::Sample;
    let mode = if sample { "sample" } else { "instrument" };
    let mode_label = if sample {
        "定时采样"
    } else {
        "函数插桩"
    };
    let count_label = if sample { "栈样本" } else { "函数调用" };
    let fallback = report.threads.iter().filter(|t| t.short_sample).count();
    let mut total = 0.0;
    let mut count = 0;
    let mut rows = 1;
    let mut placements: Vec<Placement> = Vec::new();
    let mut items = Vec::new();
    for (thread_id, thread) in report.threads.iter().enumerate() {
        let base = placements.len();
        let observations: u64 = thread.nodes.iter().map(|n| n.own).sum();
        // Scale each thread independently. A short worker with just one tick
        // should never be assigned the duration of an entire timer interval.
        let scale = if sample {
            thread.active.as_nanos() as f64 / observations.max(1) as f64
        } else {
            1.0
        };
        for node in &thread.nodes {
            let frame = frames
                .get(node.function)
                .ok_or_else(|| format!("Unknown profile symbol {}", node.function))?;
            let parent = node.parent.map(|id| base + id);
            let inclusive = node.inclusive as f64 * scale;
            let own = node.own as f64 * scale;
            count += if sample { node.own } else { node.count };
            let (start, depth) = if let Some(id) = parent {
                let p = &mut placements[id];
                let x = p.next;
                p.next += inclusive;
                (x, p.depth + 1)
            } else {
                let x = total;
                total += inclusive;
                (x, 0)
            };
            rows = rows.max(depth + 1);
            placements.push(Placement {
                start,
                next: start,
                depth,
            });
            items.push((frame, parent, thread_id, own, inclusive, node.count));
        }
    }
    let mut html = String::with_capacity(items.len() * 400 + TEMPLATE.len());
    let (header, footer) = TEMPLATE.split_once("<!-- graph -->").unwrap();
    html.push_str(header);
    let source_label = escape(&source.to_string_lossy());
    let name = escape(&source.file_name().unwrap_or_default().to_string_lossy());
    let wall = elapsed(report.wall.as_nanos() as f64);
    let active = elapsed(total);
    let threads = report.threads.len();
    let note = if sample {
        format!(
            "每 {} ms 采集一次调用栈。各线程按样本占比估算耗时。",
            INTERVAL.as_millis()
        )
    } else {
        "每次进入与退出均读取单调时钟。耗时包含插桩开销。".into()
    };
    writeln!(html,r#"<div class="caption"><h1 title="{source_label}">{name}</h1><span class="tag" data-mode="{mode}">{mode_label} · {mode}</span></div>
    <dl class="metrics">
      <div><dt>程序耗时</dt><dd>{wall}</dd></div>
      <div><dt>线程累计时间</dt><dd>{active}</dd></div>
      <div><dt id="count-label">{count_label}</dt><dd>{count}</dd></div>
      <div><dt>活跃线程</dt><dd>{threads}</dd></div>
    </dl>
    <p class="note">{note} 图中宽度表示累计耗时，百分比以所有线程的累计时间为基准。</p>"#).unwrap();
    if fallback != 0 {
        writeln!(html,r#"<p class="notice">{fallback} 个线程没有命中定时采样，改用各自首次返回前的栈快照。分析短函数可使用 <code>--mode instrument</code>。</p>"#).unwrap();
    }
    let (tools, footer) = footer.split_once("<!-- svg -->").unwrap();
    html.push_str(tools);
    let height = rows * STEP + 4;
    writeln!(html,r#"<svg id="flamegraph" role="group" aria-label="调用栈火焰图" viewBox="0 0 {WIDTH} {height}" data-total="{total}" data-step="{STEP}" width="100%" height="{height}">"#).unwrap();
    let unit = WIDTH / total.max(1.);
    for (id, (placement, (frame, parent, thread_id, own, inclusive, hits))) in
        placements.iter().zip(items).enumerate()
    {
        let Placement { start, depth, .. } = *placement;
        let parent = parent.map_or(-1, |i| i as i64);
        let thread = format!(
            "{} · {}",
            thread_id + 1,
            escape(&report.threads[thread_id].name)
        );
        let label = escape(&frame.function);
        let location = format!("{}:{}:{}", escape(&frame.file), frame.line, frame.column);
        let x = start * unit;
        let y = (rows - depth - 1) * STEP + 2;
        let w = (inclusive * unit - 1.).max(0.);
        let title = format!(
            "{label} · {location} · 累计 {} ({:.2}%) · 自身 {} ({:.2}%) · {count_label} {hits}",
            elapsed(inclusive),
            100. * inclusive / total.max(1.),
            elapsed(own),
            100. * own / total.max(1.)
        );
        let text = clip(&frame.function, w);
        // Equal symbols have equal colors at different call sites.
        let hue = frame
            .function
            .bytes()
            .fold(0u32, |n, c| n.wrapping_mul(31).wrapping_add(c as u32))
            % 37;
        let hue = hue + 10;
        let lightness = 66 + hue / 5;
        writeln!(html,r#"<g class="frame" role="button" tabindex="0" aria-label="{title}" data-id="{id}" data-parent="{parent}" data-name="{label}" data-source="{location}" data-thread="{thread}" data-start="{start}" data-depth="{depth}" data-self="{own}" data-total="{inclusive}" data-count="{hits}" transform="translate({x:.3} {y})">
<title>{title}</title><rect width="{w:.3}" height="32" rx="4" fill="hsl({hue},96%,{lightness}%)"/><text x="9" y="20">{text}</text></g>"#).unwrap();
    }
    html.push_str("</svg>");
    html.push_str(footer);
    Ok(html)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use velo_rt::profiler::{Node, ThreadReport};
    #[test]
    fn escapes_generated_names_and_preserves_parent_weights() {
        let report = Report {
            mode: Mode::Instrument,
            wall: Duration::from_millis(2),
            threads: vec![ThreadReport {
                name: "worker".into(),
                short_sample: false,
                active: Duration::from_millis(2),
                nodes: vec![
                    Node {
                        parent: None,
                        function: 0,
                        count: 1,
                        own: 400000,
                        inclusive: 2000000,
                    },
                    Node {
                        parent: Some(0),
                        function: 1,
                        count: 3,
                        own: 1600000,
                        inclusive: 1600000,
                    },
                ],
            }],
        };
        let frame = |name: &str| Frame {
            function: name.to_owned(),
            file: "a & b.vl".into(),
            line: 3,
            column: 6,
        };
        let doc = html(
            &report,
            &[
                frame("main"),
                frame(r#"</script><script>alert("!'")</script>"#),
            ],
            Path::new("a & b.vl"),
        )
        .unwrap();
        assert!(!doc.contains("<script>alert"));
        assert!(doc.contains("&lt;/script&gt;"));
        assert!(doc.contains("a &amp; b.vl:3:6"));
        assert!(doc.contains(r#"data-parent="0""#));
        assert!(doc.contains(r#"data-self="400000" data-total="2000000""#));
        assert!(doc.contains("80.00%"));
    }
}
