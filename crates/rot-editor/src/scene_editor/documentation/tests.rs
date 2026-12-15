use super::*;
use std::path::Path;

fn repository() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

/// The window maps its headings to the corpus by position, so both must
/// find the same headings with the same words.
#[test]
fn every_page_parses_with_the_headings_search_finds() {
    let corpus = docs::corpus();
    for (index, page) in PAGES.iter().enumerate() {
        let parsed = markdown::parse(page.source);
        let titles: Vec<_> = corpus
            .page_sections(index)
            .map(|section| corpus.sections()[section].title.clone())
            .collect();
        assert_eq!(parsed.heading_texts(), titles, "{}", page.path);
    }
}

/// Every link in an embedded page reaches a heading of an embedded page, a
/// repository file (and its heading, for Markdown), or an https address.
#[test]
fn every_guide_link_resolves() {
    let corpus = docs::corpus();
    let mut broken = Vec::new();
    let mut counts = [0; 3];
    for (index, page) in PAGES.iter().enumerate() {
        for target in markdown::parse(page.source).links() {
            match corpus.resolve(index, target) {
                Link::Section(_) => counts[0] += 1,
                Link::Web(_) => counts[2] += 1,
                Link::Repository { path, anchor } => {
                    counts[1] += 1;
                    let file = repository().join(path.trim_end_matches('/'));
                    if !file.exists() {
                        broken.push(format!("{}: {target} (no such file)", page.path));
                    } else if let Some(anchor) = anchor.filter(|_| path.ends_with(".md")) {
                        let text = std::fs::read_to_string(&file).unwrap();
                        if !docs::heading_anchors(&text).iter().any(|a| a == anchor) {
                            broken.push(format!("{}: {target} (no such heading)", page.path));
                        }
                    }
                }
                Link::Broken => broken.push(format!("{}: {target}", page.path)),
            }
        }
    }
    assert!(
        broken.is_empty(),
        "links that go nowhere:\n{}",
        broken.join("\n")
    );
    // The guide links mostly within itself, and to examples on GitHub.
    assert!(counts[0] > 100 && counts[1] > 50, "{counts:?}");
}

/// The upgrade page names the versions this build writes and runs; a
/// version bump fails here until the page says what changed.
#[test]
fn the_upgrade_page_names_the_current_versions() {
    use rot_behavior::*;
    let page = PAGES[docs::page_index("docs/guide/upgrading.md").unwrap()].source;
    let format = rot_scene::component_scene::FORMAT_VERSION;
    let host_apis = [
        HOST_API_VERSION,
        INPUT_HOST_API_VERSION,
        SPATIAL_HOST_API_VERSION,
        STATE_HOST_API_VERSION,
        LIFECYCLE_HOST_API_VERSION,
        GROUP_ROTATION_HOST_API_VERSION,
        KINEMATIC_HOST_API_VERSION,
    ];
    let newest_api = host_apis.into_iter().max().unwrap();
    for wanted in [
        format!("Scene format version {format}"),
        format!("Versions 1 to {}", format - 1),
        format!("`{LANGUAGE_ID}`, host API 1 to {newest_api}"),
        format!("\n## {}\n", env!("CARGO_PKG_VERSION")),
    ] {
        assert!(page.contains(&wanted), "the upgrade page lacks {wanted:?}");
    }
    // The sections run newest first, under the formats table.
    let versions: Vec<_> = docs::heading_anchors(page);
    assert_eq!(versions[1], "formats-in-this-version");
}

#[test]
fn blocks_keep_lists_code_tables_and_links() {
    let page = markdown::parse(concat!(
        "# Title\n\nIntro with **bold**, *italics*, `code` and a [link](other.md#part).\n\n",
        "1. First\n2. Second with [two](#title)\n   - Nested\n\n",
        "```lua\nlocal x = 1\n```\n\n",
        "| A | B |\n| --- | ---: |\n| [c](https://example.com) | d |\n\n",
        "## Next ##\n\n> Quoted\n\n---\n",
    ));
    assert_eq!(page.heading_texts(), ["Title", "Next"]);
    assert_eq!(
        page.links(),
        ["other.md#part", "#title", "https://example.com"]
    );
}

fn frame(
    ctx: &egui::Context,
    time: &mut f64,
    events: Vec<egui::Event>,
    docs: &mut Documentation,
) -> (egui::FullOutput, Option<String>) {
    frame_in(ctx, time, events, docs, true)
}

/// A frame with the editor's own window `focused` or not, as on a desktop
/// where another app has focus.
fn frame_in(
    ctx: &egui::Context,
    time: &mut f64,
    events: Vec<egui::Event>,
    docs: &mut Documentation,
    focused: bool,
) -> (egui::FullOutput, Option<String>) {
    *time += 1.0 / 60.0;
    let mut url = None;
    let mut output = ctx.run_ui(
        egui::RawInput {
            focused,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            time: Some(*time),
            events,
            ..Default::default()
        },
        |ui| url = docs.show(ui.ctx()),
    );
    output.textures_delta.clear();
    (output, url)
}

fn node_center(
    output: &egui::FullOutput,
    role: egui::accesskit::Role,
    name: &str,
) -> Option<egui::Pos2> {
    output
        .platform_output
        .accesskit_update
        .as_ref()?
        .nodes
        .iter()
        .find_map(|(_, node)| {
            let bounds = node.bounds()?;
            (node.role() == role && node.label().or(node.value()) == Some(name)).then(|| {
                egui::pos2(
                    ((bounds.x0 + bounds.x1) / 2.0) as f32,
                    ((bounds.y0 + bounds.y1) / 2.0) as f32,
                )
            })
        })
}

fn click(
    ctx: &egui::Context,
    time: &mut f64,
    docs: &mut Documentation,
    at: egui::Pos2,
) -> Option<String> {
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(ctx, time, vec![egui::Event::PointerMoved(at)], docs);
    frame(ctx, time, vec![button(true)], docs);
    frame(ctx, time, vec![button(false)], docs).1
}

#[test]
fn page_links_open_headings_here_and_examples_on_github() {
    use egui::accesskit::Role;
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    ctx.enable_accesskit();
    let mut time = 0.0;
    let mut docs = Documentation::default();
    docs.open_at(
        "docs/guide/physics.md",
        Some("make-a-solid-ground-and-a-falling-object"),
    );
    // A new window measures itself on its first frame.
    frame(&ctx, &mut time, vec![], &mut docs);
    let (output, _) = frame(&ctx, &mut time, vec![], &mut docs);
    let water = node_center(&output, Role::Link, "Add water").expect("the Add water link");
    assert_eq!(click(&ctx, &mut time, &mut docs, water), None);
    assert_eq!(docs.location(), ("docs/guide/look.md", Some("add-water")));
    frame(&ctx, &mut time, vec![], &mut docs);
    let (output, _) = frame(&ctx, &mut time, vec![], &mut docs);
    assert!(
        node_center(&output, Role::Heading, "Add water").is_some(),
        "the heading is in view"
    );

    docs.open_at("docs/guide/physics.md", Some("power-a-joint"));
    frame(&ctx, &mut time, vec![], &mut docs);
    let (output, _) = frame(&ctx, &mut time, vec![], &mut docs);
    let sample = node_center(&output, Role::Link, "joint motor sample").expect("the sample link");
    let url = click(&ctx, &mut time, &mut docs, sample).expect("an address for the browser");
    assert_eq!(
        url,
        docs::github_url(
            "examples/content/joint-motor/wheel-and-piston.scene.json",
            None
        )
    );
    assert_eq!(docs.location().0, "docs/guide/physics.md");
}

/// Blocks above the view are measured after a jump; the heading in view
/// must not move while they are.
#[test]
fn measuring_the_page_above_keeps_the_heading_in_place() {
    use egui::accesskit::Role;
    let corpus = docs::corpus();
    let page = docs::page_index("docs/LUA-API.md").unwrap();
    let sections: Vec<_> = corpus
        .page_sections(page)
        .map(|index| &corpus.sections()[index])
        .collect();
    let unique = |title: &str| sections.iter().filter(|s| s.title == title).count() == 1;
    let target = sections[sections.len() * 3 / 4..]
        .iter()
        .find(|section| unique(&section.title))
        .unwrap();
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    ctx.enable_accesskit();
    let mut time = 0.0;
    let mut docs = Documentation::default();
    docs.open_at("docs/LUA-API.md", Some(&target.anchor));
    frame(&ctx, &mut time, vec![], &mut docs);
    let (output, _) = frame(&ctx, &mut time, vec![], &mut docs);
    let start = node_center(&output, Role::Heading, &target.title).expect("the heading");
    let mut frames = 0;
    while docs.parsed[page]
        .as_ref()
        .is_some_and(markdown::Page::measuring)
    {
        let (output, _) = frame(&ctx, &mut time, vec![], &mut docs);
        let now = node_center(&output, Role::Heading, &target.title).expect("the heading");
        assert!((now.y - start.y).abs() < 0.5, "{start:?} moved to {now:?}");
        frames += 1;
        assert!(frames < 10_000);
    }
    assert!(frames > 0, "the page was measured over several frames");
}

/// Cost of the largest page: `cargo test -p rot-editor --bin rot-editor
/// draw_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn draw_cost() {
    use std::time::Instant;
    let largest = (0..PAGES.len())
        .max_by_key(|&page| PAGES[page].source.len())
        .unwrap();
    let start = Instant::now();
    let parsed = markdown::parse(PAGES[largest].source);
    let parse = start.elapsed();
    drop(parsed);

    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut time = 0.0;
    // Fonts load and glyphs are drawn into the atlas on first use; read the
    // page through once so the cost below is the window's own.
    let mut docs = Documentation::default();
    docs.open_at(PAGES[largest].path, None);
    for _ in 0..2000 {
        frame(&ctx, &mut time, vec![], &mut docs);
        if !docs.parsed[largest]
            .as_ref()
            .is_some_and(markdown::Page::measuring)
        {
            break;
        }
    }
    let mut docs = Documentation::default();
    docs.open_at(PAGES[largest].path, None);
    let start = Instant::now();
    frame(&ctx, &mut time, vec![], &mut docs);
    let first = start.elapsed();
    // Frames until every block out of view has been measured.
    let mut measuring = 0;
    let mut slowest = std::time::Duration::ZERO;
    let start = Instant::now();
    while docs.parsed[largest]
        .as_ref()
        .is_some_and(markdown::Page::measuring)
    {
        let frame_start = Instant::now();
        frame(&ctx, &mut time, vec![], &mut docs);
        slowest = slowest.max(frame_start.elapsed());
        measuring += 1;
    }
    let measured = start.elapsed();
    let rect = docs.rect.unwrap();
    let at = rect.center() + egui::vec2(rect.width() / 4.0, 0.0);
    frame(
        &ctx,
        &mut time,
        vec![egui::Event::PointerMoved(at)],
        &mut docs,
    );
    let frames = 120;
    let start = Instant::now();
    for _ in 0..frames {
        let scroll = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -400.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Unknown,
        };
        frame(&ctx, &mut time, vec![scroll], &mut docs);
    }
    let steady = start.elapsed() / frames;
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    println!(
        "{} ({} bytes): parse {parse:?}, first frame {first:?}, \
         {measuring} measuring frames in {measured:?} (slowest {slowest:?}), \
         scrolling frame {steady:?}; load average {}",
        PAGES[largest].path,
        PAGES[largest].source.len(),
        load.trim()
    );
}

#[test]
fn the_window_keeps_its_size_and_enter_opens_the_first_result() {
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut time = 0.0;
    let mut docs = Documentation::default();
    docs.open();
    frame(&ctx, &mut time, vec![], &mut docs);
    let opened = docs.rect;
    for _ in 0..10 {
        frame(&ctx, &mut time, vec![], &mut docs);
    }
    assert_eq!(docs.rect, opened, "the window does not grow by itself");

    frame(
        &ctx,
        &mut time,
        vec![egui::Event::Text("add physics".into())],
        &mut docs,
    );
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, &mut time, vec![enter], &mut docs);
    assert_eq!(
        docs.location(),
        ("docs/guide/physics.md", Some("add-physics"))
    );

    // Enter left the field: Escape clears the search, then closes.
    let escape = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, &mut time, vec![escape.clone()], &mut docs);
    assert!(docs.is_open() && docs.query.is_empty());
    frame(&ctx, &mut time, vec![escape], &mut docs);
    assert!(!docs.is_open());
}

#[test]
fn searching_and_reading_tables_keep_the_window_size() {
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut time = 0.0;
    let mut docs = Documentation::default();
    docs.open();
    frame(&ctx, &mut time, vec![], &mut docs);
    let opened = docs.rect.unwrap();
    frame(
        &ctx,
        &mut time,
        vec![egui::Event::Text("rigid body".into())],
        &mut docs,
    );
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, &mut time, vec![enter], &mut docs);
    assert_eq!(
        docs.location(),
        ("docs/guide/components.md", Some("rigid-body"))
    );
    // The search field's clear button once pushed the window wider every
    // frame; components.md also has the widest tables.
    for _ in 0..60 {
        frame(&ctx, &mut time, vec![], &mut docs);
    }
    assert_eq!(docs.rect.unwrap().size(), opened.size());
}

#[test]
fn escape_reaches_the_window_while_the_editor_window_is_unfocused() {
    // egui reports no widget focus while the OS window is unfocused, as in
    // the hidden UI checks; the search field still holds focus.
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut time = 0.0;
    let mut docs = Documentation::default();
    docs.open();
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame_in(&ctx, &mut time, vec![], &mut docs, false);
    frame_in(&ctx, &mut time, vec![], &mut docs, false);
    frame_in(
        &ctx,
        &mut time,
        vec![egui::Event::Text("rigid body".into())],
        &mut docs,
        false,
    );
    frame_in(
        &ctx,
        &mut time,
        vec![key(egui::Key::Escape)],
        &mut docs,
        false,
    );
    assert!(docs.is_open() && docs.query.is_empty(), "Escape clears");
    frame_in(
        &ctx,
        &mut time,
        vec![key(egui::Key::Escape)],
        &mut docs,
        false,
    );
    assert!(!docs.is_open(), "then closes");
}
