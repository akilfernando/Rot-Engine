use super::*;
use std::path::Path;

fn repository() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn hit_names(query: &str) -> Vec<(String, String)> {
    let corpus = corpus();
    corpus
        .search(query)
        .into_iter()
        .map(|hit| {
            let section = &corpus.sections()[hit.section];
            (PAGES[section.page].path.to_owned(), section.anchor.clone())
        })
        .collect()
}

#[test]
fn every_guide_page_is_in_the_corpus() {
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(repository().join("docs/guide")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with(".md") {
            let path = format!("docs/guide/{name}");
            if page_index(&path).is_none() {
                missing.push(path);
            }
        }
    }
    assert!(missing.is_empty(), "add these pages to PAGES: {missing:?}");
    for reference in ["docs/LUA-API.md", "docs/VISUAL-SCRIPT.md"] {
        assert!(page_index(reference).is_some(), "{reference}");
    }
    let mut paths: Vec<_> = PAGES.iter().map(|page| page.path).collect();
    paths.sort_unstable();
    paths.dedup();
    assert_eq!(paths.len(), PAGES.len(), "a page is listed twice");
    let corpus = corpus();
    for (index, page) in PAGES.iter().enumerate() {
        let sections = corpus.page_sections(index);
        assert!(!sections.is_empty(), "{} has no heading", page.path);
        let first = &corpus.sections()[sections.start];
        assert_eq!(
            (first.level, first.range.start),
            (1, 0),
            "{} starts with its title",
            page.path
        );
        // Sections tile the page.
        let mut end = 0;
        for section in &corpus.sections()[sections] {
            assert_eq!(section.range.start, end, "{}", page.path);
            end = section.range.end;
        }
        assert_eq!(end, page.source.len(), "{}", page.path);
    }
}

#[test]
fn rigid_body_ranks_the_component_section_first() {
    let hits = hit_names("rigid body");
    assert_eq!(
        hits[0],
        (
            "docs/guide/components.md".to_owned(),
            "rigid-body".to_owned()
        )
    );
    // Case and punctuation do not matter; a word may be the start of a longer one.
    assert_eq!(hit_names("RIGID-bod")[0], hits[0]);
}

#[test]
fn search_ranks_page_titles_then_headings_then_text() {
    let corpus = corpus();
    let tier = |hit: &Hit, words: &[&str]| {
        let section = &corpus.sections()[hit.section];
        let in_title = words
            .iter()
            .all(|word| section.title_key.contains(&format!(" {word}")));
        match (in_title, section.level) {
            (true, 1) => 0,
            (true, _) => 1,
            (false, _) => 2,
        }
    };
    for query in [
        "physics",
        "add physics",
        "camera",
        "light probe",
        "on_update",
    ] {
        let words: Vec<String> = words(query);
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let hits = corpus.search(query);
        assert!(!hits.is_empty(), "{query}");
        let tiers: Vec<_> = hits.iter().map(|hit| tier(hit, &words)).collect();
        assert!(
            tiers.windows(2).all(|pair| pair[0] <= pair[1]),
            "{query}: {tiers:?}"
        );
        assert!(hits.len() <= RESULT_LIMIT);
    }
    assert_eq!(
        hit_names("add physics")[0],
        ("docs/guide/physics.md".to_owned(), "add-physics".to_owned())
    );
    // A heading that is exactly the search beats one that only contains it,
    // and a guide page comes before the references.
    let camera = hit_names("camera");
    assert_eq!(
        camera[..2],
        [
            ("docs/guide/components.md".to_owned(), "camera".to_owned()),
            ("docs/LUA-API.md".to_owned(), "camera".to_owned()),
        ]
    );
}

#[test]
fn snippets_are_short_plain_text_around_the_match() {
    let corpus = corpus();
    for query in ["rigid body", "gravity scale", "host.self", "fixed tick"] {
        let hits = corpus.search(query);
        assert!(!hits.is_empty(), "{query}");
        for hit in hits {
            let chars = hit.snippet.chars().count();
            assert!(chars <= 2 * SNIPPET_CHARS + 2, "{query}: {}", hit.snippet);
            assert!(
                !hit.snippet.contains("**")
                    && !hit.snippet.contains('`')
                    && !hit.snippet.contains("](")
                    && !hit.snippet.contains('\n'),
                "{query}: {}",
                hit.snippet
            );
        }
    }
    let hit = &corpus.search("gravity scale")[0];
    assert!(
        hit.snippet.to_lowercase().contains("gravity scale"),
        "{}",
        hit.snippet
    );
}

#[test]
fn empty_and_oversized_searches_find_nothing() {
    let corpus = corpus();
    assert!(corpus.search("").is_empty());
    assert!(corpus.search(" ...  ").is_empty());
    assert!(corpus.search("zzqx unmatched").is_empty());
    let query = format!("camera{}", " ·".repeat((QUERY_LIMIT - 6) / 2));
    assert_eq!(query.chars().count(), QUERY_LIMIT);
    assert_eq!(corpus.search(&query), corpus.search("camera"));
    assert!(corpus.search(&(query + "·")).is_empty());
}

#[test]
fn anchors_follow_github() {
    assert_eq!(anchor("Two Bone IK"), "two-bone-ik");
    assert_eq!(anchor("AI Controller"), "ai-controller");
    assert_eq!(anchor("Color over Lifetime (2D)"), "color-over-lifetime-2d");
    assert_eq!(anchor("`host.log(msg)`"), "hostlogmsg");
    let page = "# Title\n\n## Use it\n\n```sh\n# not a heading\n```\n\n## Use it ##\n\n#hashtag\n    # code\n### Use it\n";
    assert_eq!(
        heading_anchors(page),
        ["title", "use-it", "use-it-1", "use-it-2"]
    );
}

/// Help → Authoring Guides opens each guide in the Documentation window.
#[test]
fn authoring_guides_open_embedded_headings() {
    let corpus = corpus();
    for guide in crate::authoring_guides::search("") {
        let (path, anchor) = match guide.guide_path.split_once('#') {
            Some((path, anchor)) => (path, Some(anchor)),
            None => (guide.guide_path, None),
        };
        let page = page_index(path).unwrap_or_else(|| panic!("{path} is not embedded"));
        if let Some(anchor) = anchor {
            assert!(corpus.find(page, anchor).is_some(), "{}", guide.guide_path);
        }
    }
}

#[test]
fn links_resolve_to_sections_the_repository_or_the_web() {
    let corpus = corpus();
    let physics = page_index("docs/guide/physics.md").unwrap();
    let section = |path: &str, anchor: &str| {
        Link::Section(corpus.find(page_index(path).unwrap(), anchor).unwrap())
    };
    assert_eq!(
        corpus.resolve(physics, "#freeze-axes"),
        section("docs/guide/physics.md", "freeze-axes")
    );
    assert_eq!(
        corpus.resolve(physics, "look.md#add-water"),
        section("docs/guide/look.md", "add-water")
    );
    assert_eq!(
        corpus.resolve(physics, "../LUA-API.md#joint"),
        section("docs/LUA-API.md", "joint")
    );
    assert_eq!(
        corpus.resolve(physics, "getting-started.md"),
        Link::Section(
            corpus
                .page_sections(page_index("docs/guide/getting-started.md").unwrap())
                .start
        )
    );
    assert_eq!(
        corpus.resolve(
            physics,
            "../../examples/content/joint-motor/wheel-and-piston.scene.json"
        ),
        Link::Repository {
            path: "examples/content/joint-motor/wheel-and-piston.scene.json".into(),
            anchor: None
        }
    );
    assert_eq!(
        corpus.resolve(physics, "https://example.com/a#b"),
        Link::Web("https://example.com/a#b")
    );
    for broken in [
        "#no-such-heading",
        "look.md#no-such-heading",
        "../../../outside.md",
        "/etc/passwd",
        "http://example.com",
        "mailto:someone@example.com",
    ] {
        assert_eq!(corpus.resolve(physics, broken), Link::Broken, "{broken}");
    }
    assert_eq!(
        github_url("examples/rot-yard/README.md", Some("run-it")),
        format!(
            "{}/blob/main/examples/rot-yard/README.md#run-it",
            env!("CARGO_PKG_REPOSITORY")
        )
    );
}

/// `cargo test --release -p rot-support search_cost -- --ignored --nocapture`
#[test]
#[ignore = "timing; run by hand"]
fn search_cost() {
    let started = std::time::Instant::now();
    let corpus = corpus();
    let built = started.elapsed();
    let bytes: usize = PAGES.iter().map(|page| page.source.len()).sum();
    println!(
        "corpus: {} pages, {} sections, {bytes} bytes, built in {built:?}",
        PAGES.len(),
        corpus.sections().len()
    );
    for query in ["rigid body", "camera", "a", "host.self:component", "zzqx"] {
        let rounds = 100;
        let started = std::time::Instant::now();
        let mut hits = Vec::new();
        for _ in 0..rounds {
            hits = corpus.search(query);
        }
        let each = started.elapsed() / rounds;
        println!("{query:?}: {} hits, {each:?} per search", hits.len());
        for hit in hits.iter().take(3) {
            let section = &corpus.sections()[hit.section];
            println!(
                "  {}#{} | {}",
                PAGES[section.page].path, section.anchor, hit.snippet
            );
        }
    }
}
