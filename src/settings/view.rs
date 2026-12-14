use super::{
    labels::error_message,
    ray::{Color, Ray},
    ui::{Item, Page, Ui},
};
use std::f32::consts::PI;

const WHITE: Color = Color::rgb(0xffffff);
const PINK: Color = Color::rgb(0xff61b6);
const VIOLET: Color = Color::rgb(0xbd92ff);
const INK: Color = Color::rgb(0x160719);
const DIM: Color = Color::rgb(0xa698b9);
const WARN: Color = Color::rgb(0xff98c9);

// The two polygons and eye apertures share the Store mark's 32-unit grid.
fn cat(r: &Ray) {
    let p = |(x, y): (f32, f32)| (21. + 1.55 * x, 14. + 1.55 * y);
    let fan = |origin, points: &[(f32, f32)], color| {
        for pair in points.windows(2) {
            r.triangle(p(origin), p(pair[0]), p(pair[1]), color);
        }
    };
    fan(
        (2., 21.),
        &[(2., 3.), (11., 9.), (17., 9.), (13., 28.), (12., 28.)],
        VIOLET,
    );
    fan(
        (30., 21.),
        &[(30., 3.), (21., 9.), (19., 9.), (15., 28.), (20., 28.)],
        PINK,
    );
    fan(
        (6., 14.5),
        &[(12.5, 17.), (12., 20.5), (6., 18.)],
        Color::rgb(0),
    );
    fan(
        (26., 14.5),
        &[(19.5, 17.), (20., 20.5), (26., 18.)],
        Color::rgb(0),
    );
}

// Arc length, not angular progress: the two straights and semicircles advance
// at the same speed. Start at the centre of the top edge, travel clockwise.
fn power_track(r: &Ray, cx: f32, t: f32) {
    let amber = Color::rgb(0xffc055);
    let color = if t < 0.5 {
        Color::rgb(0xff605d).mix(amber, t * 2.)
    } else {
        amber.mix(Color::rgb(0x51e294), t * 2. - 1.)
    };
    let mut left = t * (220. + 52. * PI);
    let mut last = (cx, 12.);
    let mut segment = |to: (f32, f32), len: f32| {
        if left > 0. {
            let f = (left / len).min(1.);
            r.stroke(
                last,
                (last.0 + f * (to.0 - last.0), last.1 + f * (to.1 - last.1)),
                9.,
                color,
            );
        }
        last = to;
        left -= len;
    };
    segment((cx + 55., 12.), 55.);
    for side in [1., -1.] {
        for i in 1..=24 {
            let a = i as f32 * PI / 24.;
            segment(
                (
                    cx + side * (55. + a.sin() * 26.),
                    38. - side * a.cos() * 26.,
                ),
                PI * 26. / 24.,
            );
        }
        if side > 0. {
            segment((cx - 55., 64.), 110.);
        }
    }
    segment((cx, 12.), 55.);
}

fn centered(r: &Ray, t: &str, x: f32, mid: f32, size: f32, c: Color) {
    r.text(t, x - r.measure(t, size, true) * 0.5, mid, size, true, c);
}
fn header(r: &Ray, u: &Ui, now: u64) {
    cat(r);
    let cx = r.w - 100.;
    let enabled = u.can_power();
    let c = if enabled {
        Color::rgb(0x452079)
    } else {
        Color::rgb(0x1a1324)
    };
    r.rect(cx - 86., 6.5, 172., 63., 31.5, c);
    centered(
        r,
        u.power_label(),
        cx,
        38.,
        31.,
        if enabled { WHITE } else { DIM },
    );
    if let Some(t) = u.progress(now) {
        power_track(r, cx, t);
    }
    let badge = u.status();
    let x = cx - 103. - r.measure(badge, 27., true);
    let title = u.title();
    let size = 38. * ((x - 98.) / r.measure(title, 38., true)).min(1.);
    r.text(title, 82., 38., size, true, WHITE);
    r.text(badge, x, 38., 27., true, VIOLET);
    r.rect(0., 76., r.w, 1.5, 0., Color::rgb(0x352345));
}

fn fit(r: &Ray, t: &str, max: f32, size: f32, bold: bool, suffix: bool) -> String {
    if r.measure(t, size, bold) <= max {
        return t.into();
    }
    let width = max - r.measure("…", size, bold);
    let boundaries = t
        .char_indices()
        .map(|(i, _)| i)
        .chain([t.len()])
        .collect::<Vec<_>>();
    let text = if suffix {
        let i = boundaries.partition_point(|&i| r.measure(&t[i..], size, bold) > width);
        &t[boundaries[i.min(boundaries.len() - 1)]..]
    } else {
        let i = boundaries.partition_point(|&i| r.measure(&t[..i], size, bold) <= width);
        &t[..boundaries[i.saturating_sub(1)]]
    };
    if suffix {
        format!("…{text}")
    } else {
        format!("{text}…")
    }
}

fn keyboard(r: &Ray, u: &Ui) {
    let ed = u.editor.as_ref().unwrap();
    let field = ed.field.title(u.lang);
    r.rect(18., 94., r.w - 36., 66., 7., PINK);
    r.text(field, 35., 127., 32., true, INK);
    let val = fit(
        r,
        &ed.display(),
        r.w - 94. - r.measure(field, 32., true),
        29.,
        true,
        true,
    );
    r.text(
        &val,
        r.w - 35. - r.measure(&val, 29., true),
        127.,
        29.,
        true,
        INK,
    );
    let pitch = ((r.h - 224.) / 5.).min(66.);
    let start = 178. + (4 - ed.rows()) as f32 * pitch * 0.5;
    let cell = |row, col, cells, text: &str| {
        let selected = (ed.row, ed.column) == (row, col);
        let w = (r.w - 36.) / cells as f32;
        let x = 18. + col as f32 * w;
        let y = start + row as f32 * pitch;
        let action = row == ed.rows();
        if selected {
            r.rect(x + 2., y, w - 4., pitch - 3., 6., PINK);
        }
        let color = if selected {
            INK
        } else if action {
            VIOLET
        } else {
            WHITE
        };
        centered(
            r,
            text,
            x + w / 2.,
            y + pitch / 2. - 2.,
            if action || text.len() > 1 { 26. } else { 32. },
            color,
        );
    };
    for (i, k) in ed.keys().iter().enumerate() {
        let text = if *k == b' ' {
            u.lang.t("空格", "SP").into()
        } else {
            (*k as char).to_string()
        };
        cell(i / 10, i % 10, 10, &text);
    }
    let actions = ed.actions(u.lang);
    for (i, text) in actions.iter().enumerate() {
        cell(ed.rows(), i, actions.len(), text);
    }
    if let Some(hint) = ed.hint {
        centered(r, hint, r.w / 2., r.h - 25., 24., WARN);
    } else {
        centered(r, &u.keyboard_hint(), r.w / 2., r.h - 25., 23., DIM);
    }
}

fn caption(r: &Ray, u: &Ui, err: Option<&str>) -> f32 {
    let mut y = 92.;
    if let Some(source) = u.source() {
        r.text(&source, 35., y + 18., 31., false, Color::rgb(0xc9bada));
        y += 50.;
    } else if u.page == Page::File {
        r.text("config.yaml", 35., y + 19., 37., true, WHITE);
        y += 47.;
        if let Some(scp) = u.scp() {
            let mut remaining = scp.as_str();
            // The command contains only ASCII. Wrap at a measured character,
            // including inside the path, without adding spaces to the command.
            while !remaining.is_empty() {
                let (mut n, mut end) = (1, remaining.len());
                while n < end {
                    let mid = (n + end).div_ceil(2);
                    if r.measure(&remaining[..mid], 24., false) > r.w - 70. {
                        end = mid - 1;
                    } else {
                        n = mid;
                    }
                }
                r.text(&remaining[..n], 35., y + 13., 24., false, DIM);
                remaining = &remaining[n..];
                y += 28.;
            }
        }
        y += 10.;
    }
    if let Some(message) = err {
        let size = 27. * ((r.w - 70.) / r.measure(message, 27., true)).min(1.);
        r.text(message, 35., y + 16., size, true, WARN);
        y += 39.;
    }
    y
}

fn highlighter(u: &Ui, now: u64) -> Color {
    if u.confirm {
        return Color::rgb(0xffa1d8);
    }
    if u.reduced {
        return PINK;
    }
    let t = u
        .highlight
        .map_or(1., |at| (now.saturating_sub(at) as f32 / 220.).min(1.));
    WHITE.mix(PINK, 1. - (1. - t) * (1. - t))
}

// (thumb top, thumb height, track top, travel). No visible track on the handheld.
pub fn rail(r: &Ray, u: &Ui) -> Option<(f32, f32, f32, f32)> {
    if u.rows.len() <= u.visible() || u.editor.is_some() || u.page != Page::Manual {
        return None;
    }
    let y = if u.problem().is_some() { 143. } else { 104. };
    let h = r.h - y - 33.;
    let thumb = (h * (u.visible() as f32 / u.rows.len() as f32).min(0.38)).max(20.);
    let top = y + (h - thumb) * u.top as f32 / (u.rows.len() - u.visible()) as f32;
    Some((top, thumb, y, h - thumb))
}

pub fn draw(r: &mut Ray, u: &Ui, now: u64, dragging: bool) -> Result<(), &'static str> {
    let mut glyphs = format!("{}{}{}", u.title(), u.status(), u.power_label());
    let error = u.problem().map(|e| error_message(e, u.lang));
    let mut rows = Vec::new();
    if let Some(ed) = &u.editor {
        glyphs.push_str(ed.field.title(u.lang));
        glyphs.push_str(&ed.display());
        glyphs.push_str(ed.hint.unwrap_or_default());
        glyphs.push_str(&ed.actions(u.lang).concat());
        glyphs.push_str(&u.keyboard_hint());
        glyphs.push_str(u.lang.t("空格", "SP"));
    } else {
        glyphs.push_str(error.unwrap_or_default());
        glyphs.push_str(&u.source().unwrap_or_default());
        for (i, &item) in u.rows.iter().enumerate().skip(u.top).take(u.visible()) {
            let selected = i == u.selected;
            let (name, value, alpha) = u.row_label(item, u.confirm && selected, now);
            glyphs.push_str(&name);
            glyphs.push_str(&value);
            rows.push((item, selected, name, value, alpha));
        }
    }
    r.begin(&glyphs)?;
    header(r, u, now);
    if u.editor.is_some() {
        keyboard(r, u);
        return Ok(());
    }
    let mut y = caption(r, u, error);
    let manual = u.page == Page::Manual;
    let margin = if manual { 39. } else { 18. };
    let gap = if manual { 7. } else { 5. };
    let pitch = ((r.h - 20. - y + gap) / u.visible() as f32).min(if manual { 112. } else { 76. });
    if u.page == Page::Home && !u.state.saved {
        y += (r.h - y - 20. - pitch * rows.len() as f32 + gap) / 2.;
    }
    for (item, selected, name, value, alpha) in rows {
        let h = pitch - gap;
        let center = y + h / 2.;
        let right = r.w - margin - 17.;
        if selected {
            r.rect(18., y, r.w - 18. - margin, h, 7., highlighter(u, now));
        }
        let width = right - 35.;
        let small = matches!(item, Item::Adjustment(_) | Item::Domain(..));
        let size = if small { 27. } else { 36. };
        let label_width = r.measure(&name, size, selected);
        let value_width = r.measure(&value, 29., selected);
        let max_value = (width - 19. - label_width.min(width * 0.38)).max(width * 0.55);
        let value_size = if small && value_width > max_value {
            29. * max_value / value_width
        } else {
            29.
        };
        // Hostnames are consent information. Keep every character visible.
        let value = if small {
            value
        } else {
            fit(r, &value, max_value, value_size, selected, false)
        };
        let x = right - r.measure(&value, value_size, selected);
        let size = if small && label_width > x - 54. {
            size * (x - 54.) / label_width
        } else {
            size
        };
        let label = if small {
            name
        } else {
            fit(r, &name, x - 54., size, selected, false)
        };
        let fg = if selected { INK } else { WHITE };
        let val_color = if selected { INK } else { VIOLET };
        r.text(&label, 35., center, size, selected, fg);
        r.text(
            &value,
            x,
            center,
            value_size,
            selected,
            val_color.alpha(alpha),
        );
        y += pitch;
    }
    if let Some((top, height, _, _)) = rail(r, u) {
        r.rect(
            r.w - 22.,
            top,
            5.,
            height,
            2.5,
            if dragging { PINK } else { VIOLET },
        );
    }
    Ok(())
}
