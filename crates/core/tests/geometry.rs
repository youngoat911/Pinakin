//! Properties of the maths that turns a region into pixels. A wrong crop shows
//! more of the screen than was asked for, so these try many layouts and scales.
//! What a crop may cover is worked out here in whole numbers, not with the
//! floats that the code uses.

use pinakin_core::geometry::{
    Area, Crop, Display, PixelRect, Rect, Target, area_to_pixels, desktop_bounds, resolve_target, to_pixels,
};
use proptest::prelude::*;
use proptest::test_runner::TestCaseResult;

/// Monitors with one scale, and the portal's image of all of them.
#[derive(Debug, Clone)]
struct Desktop {
    displays: Vec<Display>,
    bounds: Rect,
    image: (u32, u32),
}

/// Wayland's fractional scales are steps of 1/120. Below 1 is rare but real:
/// some people zoom a large TV out.
fn scale() -> impl Strategy<Value = u32> {
    prop_oneof![Just(120), Just(150), Just(180), Just(240), 30..=360u32]
}

/// One to three monitors, on any side of the origin.
fn desktop() -> impl Strategy<Value = Desktop> {
    let monitor = (-6000..=6000i32, -6000..=6000i32, 16..=5120u32, 16..=2880u32);
    (prop::collection::vec(monitor, 1..=3), scale()).prop_map(|(monitors, scale)| {
        let display = |(i, (x, y, width, height)): (usize, _)| Display {
            name: format!("M-{i}"),
            logical: Rect { x, y, width, height },
            scale: f64::from(scale) / 120.0,
        };
        let displays: Vec<_> = monitors.into_iter().enumerate().map(display).collect();
        let bounds = desktop_bounds(&displays).unwrap();
        let pixels = |logical: u32| (logical * scale + 60) / 120;
        let image = (pixels(bounds.width), pixels(bounds.height));
        Desktop { displays, bounds, image }
    })
}

fn desktop_and_display() -> impl Strategy<Value = (Desktop, usize)> {
    desktop().prop_flat_map(|d| {
        let count = d.displays.len();
        (Just(d), 0..count)
    })
}

/// Where a part of `0..len` starts and how long it is. Often at an edge, and
/// often only one long.
fn part(len: u32) -> impl Strategy<Value = (u32, u32)> {
    prop_oneof![Just(0), Just(len - 1), 0..len].prop_flat_map(move |start| {
        let rest = len - start;
        (Just(start), prop_oneof![Just(1), Just(rest), 1..=rest])
    })
}

fn region_in(outer: Rect) -> impl Strategy<Value = Rect> {
    (part(outer.width), part(outer.height)).prop_map(move |((x, width), (y, height))| Rect {
        x: outer.x + x as i32,
        y: outer.y + y as i32,
        width,
        height,
    })
}

/// A desktop, one of its monitors, and a region inside that monitor.
fn desktop_and_region() -> impl Strategy<Value = (Desktop, usize, Rect)> {
    desktop_and_display().prop_flat_map(|(d, i)| {
        let region = region_in(d.displays[i].logical);
        (Just(d), Just(i), region)
    })
}

/// One axis: `logical` units are shown on `pixels` pixels, `from..to` was asked
/// for, and the crop is `len` pixels from `start`. Each edge must be the pixel
/// edge nearest to it, so the crop reaches at most half a pixel outside.
fn check_axis(logical: i64, pixels: u32, (from, to): (i64, i64), start: u32, len: u32) -> TestCaseResult {
    let [logical, pixels, from, to] = [logical, i64::from(pixels), from, to].map(i128::from);
    let [start, len] = [start, len].map(i128::from);
    let end = start + len;
    prop_assert!(len > 0 && end <= pixels, "{start}..{end} of {pixels} pixels");
    // Both sides are multiplied by `2 * logical`, so nothing is rounded here.
    let nearest = |edge: i128, asked: i128| (2 * (edge * logical - asked * pixels)).abs() <= logical;
    if nearest(start, from) && nearest(end, to) {
        return Ok(());
    }
    // Below scale 1 a region can be smaller than a pixel. No crop fits such a
    // region, and the best one is the pixel that its middle is in.
    let smaller = (to - from) * pixels < logical;
    let middle = (from + to) * pixels;
    let holds_middle = 2 * start * logical <= middle && middle <= 2 * end * logical;
    prop_assert!(
        smaller && len == 1 && holds_middle,
        "{from}..{to} of {logical} became {start}..{end} of {pixels} pixels"
    );
    Ok(())
}

fn inside(inner: PixelRect, outer: PixelRect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

proptest! {
    // A failure prints the smallest input that shows it. Without this it would
    // also leave a file next to the test.
    #![proptest_config(ProptestConfig { cases: 10_000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn a_region_prints_as_it_was_written(x: i32, y: i32, width in 1u32.., height in 1u32..) {
        let text = format!("{x},{y},{width},{height}");
        let region: Rect = text.parse().unwrap();
        prop_assert_eq!(region, Rect { x, y, width, height });
        prop_assert_eq!(region.to_string(), text);
    }

    #[test]
    fn other_text_is_an_error_or_a_region_with_a_size(text in "(-?[0-9]{1,3},){2}[0-9]{1,2},[0-9]{1,2}|[-+0-9 ,.x]{0,30}|.*") {
        if let Ok(region) = text.parse::<Rect>() {
            prop_assert!(region.width > 0 && region.height > 0);
            prop_assert_eq!(region.to_string().parse::<Rect>().unwrap(), region);
        }
    }

    #[test]
    fn a_crop_covers_the_region_and_nothing_else((desktop, display, region) in desktop_and_region()) {
        let Desktop { displays, bounds, image: (w, h) } = &desktop;
        let crop = resolve_target(&Target::Region(region), displays).unwrap().unwrap();
        let px = to_pixels(&crop, *w, *h).unwrap();

        let from = |at: i32, origin: i32| i64::from(at) - i64::from(origin);
        let (x, y) = (from(region.x, bounds.x), from(region.y, bounds.y));
        check_axis(bounds.width.into(), *w, (x, x + i64::from(region.width)), px.x, px.width)?;
        check_axis(bounds.height.into(), *h, (y, y + i64::from(region.height)), px.y, px.height)?;

        // It also stays inside the image of the monitor that the region is on.
        // Only below scale 1 can the pixel of a tiny one belong to two monitors.
        let whole = Crop { target: displays[display].logical, bounds: *bounds };
        let whole = to_pixels(&whole, *w, *h).unwrap();
        let tiny = displays[display].scale < 1.0 && (px.width == 1 || px.height == 1);
        prop_assert!(inside(px, whole) || tiny, "{px:?} is not inside {whole:?}");
    }

    #[test]
    fn a_region_that_leaves_the_desktop_is_refused(
        (desktop, region) in desktop().prop_flat_map(|d| {
            let region = region_in(d.bounds);
            (Just(d), region)
        }),
        // One unit is enough to leave it.
        dx in prop_oneof![-1..=1, any::<i32>()],
        dy in prop_oneof![-1..=1, any::<i32>()],
    ) {
        let region = Rect { x: region.x.saturating_add(dx), y: region.y.saturating_add(dy), ..region };
        let fits = |at: i32, len: u32, from: i32, size: u32| {
            at >= from && i64::from(at) + i64::from(len) <= i64::from(from) + i64::from(size)
        };
        let b = desktop.bounds;
        let fits = fits(region.x, region.width, b.x, b.width) && fits(region.y, region.height, b.y, b.height);
        prop_assert_eq!(resolve_target(&Target::Region(region), &desktop.displays).is_ok(), fits);
    }

    #[test]
    fn mixed_or_unknown_scales_are_refused(
        (desktop, changed) in desktop_and_display(),
        // The next step, any other scale, or none that makes sense.
        scale in prop_oneof![
            Just(None),
            scale().prop_map(|s| Some(f64::from(s) / 120.0)),
            prop::sample::select(vec![0.0, -1.0, f64::NAN, f64::INFINITY]).prop_map(Some),
        ],
    ) {
        let mut displays = desktop.displays;
        let scale = scale.unwrap_or(displays[changed].scale + 1.0 / 120.0);
        displays[changed].scale = scale;
        let known = scale.is_finite() && scale > 0.0;
        let safe = known && displays.iter().all(|d| d.scale == scale);
        for display in &displays {
            for target in [Target::Display(display.name.clone()), Target::Region(display.logical)] {
                let crop = resolve_target(&target, &displays);
                prop_assert_eq!(crop.is_ok(), safe, "{:?}", crop);
            }
        }
        prop_assert_eq!(resolve_target(&Target::Full, &displays).unwrap(), None);
    }

    /// The same for an area drawn with the pointer. It is given in fractions of
    /// a logical pixel, and may reach past the monitor, where it is cut off.
    #[test]
    fn a_drawn_area_covers_what_was_drawn_on_its_monitor(
        (desktop, display) in desktop_and_display(),
        x in -64_000..=1_400_000i32,
        y in -64_000..=800_000i32,
        width in prop_oneof![1..=600i32, 1..=1_400_000i32],
        height in prop_oneof![1..=600i32, 1..=800_000i32],
    ) {
        // In 1/256 of a logical pixel, which a float holds exactly.
        const PARTS: i64 = 256;
        let Desktop { displays, bounds, image: (w, h) } = &desktop;
        let at = displays[display].logical;
        let [ax, ay, aw, ah] = [x, y, width, height].map(|v| f64::from(v) / PARTS as f64);
        let area = Area { x: ax, y: ay, width: aw, height: ah };

        let cut = |from: i32, len: i32, size: u32, origin: i64| {
            let end = i64::from(size) * PARTS;
            let clamp = |v: i64| origin * PARTS + v.clamp(0, end);
            (clamp(from.into()), clamp(i64::from(from) + i64::from(len)))
        };
        let shown_x = cut(x, width, at.width, i64::from(at.x) - i64::from(bounds.x));
        let shown_y = cut(y, height, at.height, i64::from(at.y) - i64::from(bounds.y));

        match area_to_pixels(&at, bounds, &area, *w, *h) {
            Ok(px) => {
                check_axis(i64::from(bounds.width) * PARTS, *w, shown_x, px.x, px.width)?;
                check_axis(i64::from(bounds.height) * PARTS, *h, shown_y, px.y, px.height)?;
                let whole = to_pixels(&Crop { target: at, bounds: *bounds }, *w, *h).unwrap();
                prop_assert!(inside(px, whole), "{px:?} is not inside {whole:?}");
            }
            // Refused: less than a pixel of it is on the monitor.
            Err(_) => {
                let small = |(from, to): (i64, i64), logical: u32, pixels: u32| {
                    i128::from(to - from) * i128::from(pixels) < i128::from(logical) * i128::from(PARTS)
                };
                prop_assert!(small(shown_x, bounds.width, *w) || small(shown_y, bounds.height, *h));
            }
        }
    }
}
