//! Short authoring guides shared by the editor and the MCP adapter.

/// Maximum number of characters accepted by the guide search.
pub const QUERY_LIMIT: usize = 120;

#[derive(serde::Serialize)]
pub struct AuthoringGuide {
    pub topic: &'static str,
    pub revision: &'static str,
    pub title: &'static str,
    pub applicability: &'static str,
    pub choice: &'static str,
    pub scope: &'static str,
    pub check: &'static str,
    /// Repository-relative guide path, optionally with a section anchor.
    pub guide_path: &'static str,
    #[serde(skip)]
    terms: &'static [&'static str],
}

// Keep values and full procedures in the owning guides and detail topics.
static GUIDES: &[AuthoringGuide] = &[
    AuthoringGuide {
        topic: "topic:walk_controller",
        revision: "1",
        title: "Walk Controller",
        applicability: "Start third-person movement in the Linux editor's Basic 3D project.",
        choice: "Use the Walk Controller Lua starter, a Character Controller and two Input Actions.",
        scope: "Tune walking speed and fit the character and floor collision.",
        check: "In Play, walk through the doorway and over the step, then check that the wall stops you.",
        guide_path: "docs/guide/walk-controller.md",
        terms: &[
            "walk", "walking", "controller", "movement", "move", "moving", "locomotion", "wasd",
            "character", "keyboard", "collision", "third person",
        ],
    },
    AuthoringGuide {
        topic: "topic:camera_framing",
        revision: "1",
        title: "Third-person camera framing",
        applicability: "Frame a target with a Third Person Follow camera, as in Cart Course.",
        choice: "Try Closer or Wider framing in the Arm Distance Examples.",
        scope: "Change only Arm Distance to compare the starting framings.",
        check: "Compare the same Game view, then check in Play that walls pull the camera in and it extends when clear.",
        guide_path: "docs/guide/scene.md#set-up-a-third-person-camera",
        terms: &[
            "camera", "cameras", "framing", "frame", "follow", "chase", "cart", "course", "closer",
            "wider", "arm distance", "third person",
        ],
    },
    AuthoringGuide {
        topic: "topic:harbor_bell_lighting",
        revision: "1",
        title: "Harbor Bell lighting",
        applicability: "Compare outdoor light and a stone material in the Harbor Bell sample.",
        choice: "Try a cool overcast coast and a warm low sun, then compare stone roughness.",
        scope: "Hold the Game camera, view size and exposure fixed for the lighting comparison.",
        check: "Compare the pedestal's top and sides, the bell's highlight and the horizon in Game.",
        guide_path: "docs/guide/harbor-bell-lighting.md",
        terms: &[
            "lighting", "light", "lights", "harbor", "bell", "overcast", "sun", "sky", "sunset",
            "roughness", "stone", "exposure", "warm", "cool",
        ],
    },
];

/// Find guides by case-insensitive words and phrases, in index order. A query
/// can cover several authoring tasks.
/// An empty search returns the complete index. Oversized searches return none.
pub fn search(query: &str) -> Vec<&'static AuthoringGuide> {
    if query.chars().take(QUERY_LIMIT + 1).count() > QUERY_LIMIT {
        return Vec::new();
    }
    if query.trim().is_empty() {
        return GUIDES.iter().collect();
    }
    let words: Vec<_> = query
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    GUIDES
        .iter()
        .filter(|guide| {
            guide.terms.iter().any(|term| {
                let parts = term.split_ascii_whitespace();
                let count = parts.clone().count();
                count > 0
                    && words.windows(count).any(|window| {
                        window
                            .iter()
                            .zip(parts.clone())
                            .all(|(word, part)| part.eq_ignore_ascii_case(word))
                    })
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_curated_words_in_stable_order() {
        let topics = |query| {
            search(query)
                .into_iter()
                .map(|guide| guide.topic)
                .collect::<Vec<_>>()
        };
        let all = [
            "topic:walk_controller",
            "topic:camera_framing",
            "topic:harbor_bell_lighting",
        ];
        assert_eq!(topics(" \n\t"), all);
        assert_eq!(topics("CAMERA and movement"), all[..2]);
        assert_eq!(topics("warm, overcast"), all[2..]);
        assert_eq!(topics("walk"), all[..1]);
        assert_eq!(topics("collision"), all[..1]);
        assert_eq!(topics("Arm Distance"), all[1..2]);
        assert_eq!(topics("THIRD-person"), all[..2]);
        assert!(topics("third in first person").is_empty());
        assert!(topics("fireworks").is_empty());
        assert!(topics("scamERAS").is_empty());
        assert!(topics("...").is_empty());
    }

    #[test]
    fn search_applies_the_same_character_limit_to_every_query() {
        let query = format!("walk {}", "é".repeat(QUERY_LIMIT - 5));
        assert_eq!(search(&query)[0].topic, "topic:walk_controller");
        assert!(search(&(query + "é")).is_empty());
        assert!(search(&" ".repeat(QUERY_LIMIT + 1)).is_empty());
    }
}
