//! Keeps the mods' windows over the game in step with the games that are running.
use crate::{broker_window::BrokerWindow, edge_window::EdgeWindow, preset_switch::Presets};
use gpui::*;
use std::sync::Arc;
use toolbox_native::{broker_checker, edge_ui, frontend::ModScreens, preset_switch, screens::Bell};

struct Edge {
    screen: Arc<edge_ui::Screen>,
    window: WindowHandle<EdgeWindow>,
}
struct Broker {
    screen: Arc<broker_checker::Screen>,
    window: WindowHandle<BrokerWindow>,
}
#[derive(Default)]
struct Open {
    brokers: Vec<Broker>,
    edges: Vec<Edge>,
    presets: Vec<Entity<Presets>>,
}
impl Global for Open {}

/// Calls `heard` in the app every time the mod rings, until it returns false.
fn listen(bell: &Bell, cx: &mut App, heard: impl Fn(&mut App) -> bool + 'static) {
    let (ring, rang) = async_channel::bounded(1);
    bell.listen(Arc::new(move || {
        let _ = ring.try_send(());
    }));
    cx.spawn(async move |cx| {
        while rang.recv().await.is_ok() && cx.update(|cx| heard(cx)) {}
    })
    .detach();
}
/// Opens the windows that games want now, and closes the ones of games that are gone.
pub fn sync(wanted: ModScreens, cx: &mut App) {
    let mut open = std::mem::take(cx.default_global::<Open>());
    open.edges.retain(|edge| {
        let keep = edge.screen.now().open && wanted.edges.iter().any(|screen| Arc::ptr_eq(screen, &edge.screen));
        if !keep {
            let _ = edge.window.update(cx, |view, window, _| view.close(window));
        }
        // Gone if the player closed the window.
        keep && edge.window.update(cx, |_, _, _| ()).is_ok()
    });
    for screen in wanted.edges.iter().filter(|screen| screen.now().open) {
        if open.edges.iter().any(|edge| Arc::ptr_eq(&edge.screen, screen)) {
            continue;
        }
        match EdgeWindow::open(screen.clone(), true, cx) {
            Ok(window) => {
                listen(&screen.desk.bell, cx, move |cx| window.update(cx, |view, window, cx| view.refresh(window, cx)).is_ok());
                open.edges.push(Edge { screen: screen.clone(), window });
            }
            Err(error) => {
                eprintln!("Warrior Edge UI: {error:#}");
                screen.closed();
            }
        }
    }
    open.brokers.retain(|broker| {
        let keep = broker.screen.is_open() && wanted.brokers.iter().any(|screen| Arc::ptr_eq(screen, &broker.screen));
        if !keep {
            let _ = broker.window.update(cx, |view, window, _| view.close(window));
        }
        keep && broker.window.update(cx, |_, _, _| ()).is_ok()
    });
    for screen in wanted.brokers.iter().filter(|screen| screen.is_open()) {
        if open.brokers.iter().any(|broker| Arc::ptr_eq(&broker.screen, screen)) {
            continue;
        }
        match BrokerWindow::open(screen.clone(), true, cx) {
            Ok(window) => {
                listen(&screen.desk.bell, cx, move |cx| window.update(cx, |view, window, cx| view.refresh(window, cx)).is_ok());
                open.brokers.push(Broker { screen: screen.clone(), window });
            }
            Err(error) => {
                eprintln!("Broker Checker: {error:#}");
                screen.close();
            }
        }
    }
    open.presets.retain(|presets| {
        let keep = wanted.presets.iter().any(|screen| Arc::ptr_eq(screen, &presets.read(cx).screen));
        if !keep {
            presets.update(cx, |presets, cx| presets.close(cx));
        }
        keep
    });
    for screen in &wanted.presets {
        if let Some(known) = open.presets.iter().find(|presets| Arc::ptr_eq(&presets.read(cx).screen, screen)) {
            known.clone().update(cx, |presets, cx| presets.refresh(cx));
            continue;
        }
        let presets = Presets::new(screen.clone(), true, cx);
        presets.update(cx, |presets, cx| presets.refresh(cx));
        let weak = presets.downgrade();
        listen(&screen.desk.bell, cx, move |cx| weak.update(cx, |presets, cx| presets.refresh(cx)).is_ok());
        open.presets.push(presets);
    }
    cx.set_global(open);
}
/// Nothing may stay on the screen once Toolbox stops.
pub fn close(cx: &mut App) {
    sync(ModScreens::default(), cx);
}
/// Opens Preset Switch's window for every running game. False if there is none.
pub fn open_presets(wanted: &ModScreens) -> bool {
    for screen in &wanted.presets {
        screen.send(preset_switch::Action::OpenManager);
    }
    !wanted.presets.is_empty()
}

/// Presets to look at, without a game.
#[cfg(any(all(feature = "ui-verify", feature = "shinra-preview"), all(test, feature = "ui-verify")))]
pub fn sample_presets() -> preset_switch::View {
    use preset_switch::{Current, Learned, Preset, Scope, Thing, View};
    let thing = |place: &str, name: &str, here| Thing { place: place.into(), name: name.into(), here };
    let tank = Preset {
        name: "tank".into(),
        icon: "shield".into(),
        on_bar: true,
        parts: [true; 7],
        matches: [Some(true); 7],
        active: true,
        hotkey: "Ctrl+Alt+1".into(),
        equip: Some(vec![thing("weapon", "Dark Glaive", true), thing("chest", "Guile Hauberk", false)]),
        costume: vec![thing("costume", "Black Suit", true)],
        servants: vec![thing("pet", "Terron", true)],
        card_preset: Some(0),
        talents: Some(1),
        crests: Some(14),
        polish: Some(22),
        ..Default::default()
    };
    let dps = Preset {
        name: "dps".into(),
        icon: "sword".into(),
        active: false,
        hotkey: String::new(),
        parts: [true, true, true, true, true, false, true],
        matches: [Some(false), Some(true), None, Some(true), Some(false), Some(true), Some(true)],
        missing: vec!["talent page 3".into()],
        ..tank.clone()
    };
    let shared = Preset {
        name: "heal".into(),
        icon: "heal".into(),
        scope: Scope::Shared,
        unsaved: true,
        characters: vec!["Mystic".into()],
        on_bar: true,
        parts: [true; 7],
        ..Default::default()
    };
    View {
        character: Some("Sample".into()),
        current: Current { equip: Some(16), card_preset: Some(0), talents: Some(1), crests: Some(14), polish: Some(22) },
        presets: vec![tank, dps, shared],
        learned: Learned { pages: 2, page_template: true, polish: 9, polish_template: false },
        ..Default::default()
    }
}
/// Listings to look at, without a game.
#[cfg(any(all(feature = "ui-verify", feature = "shinra-preview"), all(test, feature = "ui-verify")))]
pub fn sample_listings() -> broker_checker::View {
    use broker_checker::{Row, Stat, Status, View};
    let stat = |name: &str, value, color: &str| Some(Stat { name: name.into(), value, color: color.into() });
    let row = |place: usize, name: &str, variant: &str, effect: (&str, &str), gold: i64, stats| Row {
        search: 1,
        page: (place as i32 - 1) / 3,
        place: (place - 1) % 3 + 1,
        listing: place as u32,
        name: name.into(),
        seller: format!("Seller{place}"),
        group: "Weapon".into(),
        kind: "Парные клинки".into(),
        variant: variant.into(),
        price: gold * 9000,
        buyout: gold * 10_000,
        status: Status::Ok,
        checked: true,
        effect: effect.0.into(),
        effect_color: effect.1.into(),
        stats,
    };
    let (storm, volley) = (("Magic Storm IV", "#FFB900"), ("Volley III", "#00BFFF"));
    let power = |value, color| stat("Physical Amplification", value, color);
    let crit = |value, color| stat("Physical Crit Multiplier", value, color);
    let mut rows = vec![
        row(1, "Магические парные клинки", "Магические", storm, 120_000, vec![power(5271., "#FFB900"), crit(0.051, "#FFB900")]),
        row(2, "Героические парные клинки", "Героические", volley, 45_500, vec![crit(0.034, "#00BFFF"), power(3100., "#00BFFF")]),
        row(3, "Магические парные клинки", "Магические", volley, 38_000, vec![power(2100., "#4DD24D"), stat("Attack Speed", 2.5, "#4DD24D")]),
        row(4, "Парные клинки", "", ("", ""), 9_000, vec![]),
        row(5, "Героические парные клинки", "Героические", storm, 99_999, vec![power(5271., "#FFB900"), None]),
        row(6, "Героические парные клинки", "Героические", ("", ""), 12_345_678, vec![]),
    ];
    rows[3].status = Status::None;
    rows[4].status = Status::Unknown;
    (rows[5].status, rows[5].checked) = (Status::Waiting, false);
    View { open: true, times: 1, rows, message: "Reading page 2 of 2, listing 3 of 3".into(), search: 1, running: false, can_scan: true }
}
/// Opens one of the windows for a picture: `edge:10`, `bar`, `manager:look`, `manager:edit:tank`, `broker:pick-effect`.
#[cfg(all(feature = "ui-verify", feature = "shinra-preview"))]
pub fn preview(root: &std::path::Path, page: &str, cx: &mut App) -> anyhow::Result<AnyWindowHandle> {
    let settings = |id: &str| toolbox_native::settings::Settings::load(&root.join("modules").join(id).join("config.json"), id);
    if let Some(edge) = page.strip_prefix("edge:") {
        let screen = edge_ui::Screen::sample(settings(edge_ui::ID)?, root, edge.parse()?);
        return Ok(EdgeWindow::open(screen, false, cx)?.into());
    }
    if let Some(page) = page.strip_prefix("broker:") {
        let screen = broker_checker::Screen::sample(settings(broker_checker::ID)?, &sample_listings());
        let window = BrokerWindow::open(screen, false, cx)?;
        window.update(cx, |view, window, cx| view.preview(page, window, cx))?;
        return Ok(window.into());
    }
    let screen = preset_switch::Screen::sample(settings(preset_switch::ID)?, sample_presets());
    let presets = Presets::new(screen, false, cx);
    presets.update(cx, |presets, cx| presets.refresh(cx));
    let (bar, manager) = presets.read(cx).windows();
    let window = match page.strip_prefix("manager:") {
        Some(page) => {
            let scroll = std::env::var("OVERLAY_SCROLL").ok().and_then(|scroll| scroll.parse().ok()).unwrap_or(0.);
            presets.update(cx, |presets, cx| presets.preview(page, scroll, cx));
            manager
        }
        None => bar,
    };
    // Keep it for as long as the picture takes.
    cx.default_global::<Open>().presets.push(presets);
    window.ok_or_else(|| anyhow::anyhow!("The window didn't open"))
}
