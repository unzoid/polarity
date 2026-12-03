//! Profile avatar catalog, ported from `src/lib/account/avatars.ts`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarGroup {
    Abstract,
    People,
    Friends,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvatarDef {
    pub id: &'static str,
    pub style: &'static str,
    pub from: &'static str,
    pub to: &'static str,
    pub group: AvatarGroup,
}

pub const AVATARS: &[AvatarDef] = &[
    AvatarDef { id: "aurora", style: "glass", from: "#1d4ed8", to: "#22d3ee", group: AvatarGroup::Abstract },
    AvatarDef { id: "ember", style: "glass", from: "#c2410c", to: "#facc15", group: AvatarGroup::Abstract },
    AvatarDef { id: "lagoon", style: "glass", from: "#0f766e", to: "#5eead4", group: AvatarGroup::Abstract },
    AvatarDef { id: "dusk", style: "glass", from: "#6d28d9", to: "#f472b6", group: AvatarGroup::Abstract },
    AvatarDef { id: "moss", style: "glass", from: "#3f6212", to: "#a3e635", group: AvatarGroup::Abstract },
    AvatarDef { id: "tide", style: "glass", from: "#1e3a8a", to: "#818cf8", group: AvatarGroup::Abstract },
    AvatarDef { id: "coral", style: "glass", from: "#be123c", to: "#fb923c", group: AvatarGroup::Abstract },
    AvatarDef { id: "graphite", style: "glass", from: "#27272a", to: "#a1a1aa", group: AvatarGroup::Abstract },
    AvatarDef { id: "ada", style: "notionists", from: "#fde68a", to: "#fcd34d", group: AvatarGroup::People },
    AvatarDef { id: "milo", style: "notionists", from: "#bae6fd", to: "#7dd3fc", group: AvatarGroup::People },
    AvatarDef { id: "noor", style: "notionists", from: "#fbcfe8", to: "#f9a8d4", group: AvatarGroup::People },
    AvatarDef { id: "kai", style: "notionists", from: "#bbf7d0", to: "#86efac", group: AvatarGroup::People },
    AvatarDef { id: "iris", style: "notionists", from: "#ddd6fe", to: "#c4b5fd", group: AvatarGroup::People },
    AvatarDef { id: "otto", style: "notionists", from: "#fed7aa", to: "#fdba74", group: AvatarGroup::People },
    AvatarDef { id: "luz", style: "notionists", from: "#a5f3fc", to: "#67e8f9", group: AvatarGroup::People },
    AvatarDef { id: "rex", style: "notionists", from: "#e5e7eb", to: "#d1d5db", group: AvatarGroup::People },
    AvatarDef { id: "pip", style: "thumbs", from: "#f43f5e", to: "#fb7185", group: AvatarGroup::Friends },
    AvatarDef { id: "bo", style: "thumbs", from: "#0ea5e9", to: "#38bdf8", group: AvatarGroup::Friends },
    AvatarDef { id: "zuzu", style: "thumbs", from: "#10b981", to: "#34d399", group: AvatarGroup::Friends },
    AvatarDef { id: "momo", style: "thumbs", from: "#8b5cf6", to: "#a78bfa", group: AvatarGroup::Friends },
    AvatarDef { id: "tok", style: "thumbs", from: "#f59e0b", to: "#fbbf24", group: AvatarGroup::Friends },
    AvatarDef { id: "fig", style: "thumbs", from: "#ec4899", to: "#f472b6", group: AvatarGroup::Friends },
];

fn legacy_alias(id: &str) -> Option<&'static str> {
    Some(match id {
        "blue" => "aurora",
        "amber" => "ember",
        "green" => "lagoon",
        "red" => "coral",
        "violet" => "dusk",
        "teal" => "tide",
        "pink" => "noor",
        "slate" => "graphite",
        "orange" => "otto",
        "lime" => "moss",
        "cat" => "pip",
        "bear" => "bo",
        "robot" => "rex",
        "alien" => "momo",
        "ghost" => "iris",
        "monster" => "fig",
        "fox" => "kai",
        "frog" => "zuzu",
        "panda" => "milo",
        "owl" => "ada",
        _ => return None,
    })
}

pub fn avatar_def(id: &str) -> &'static AvatarDef {
    let resolved = legacy_alias(id).unwrap_or(id);
    AVATARS.iter().find(|a| a.id == resolved).unwrap_or(&AVATARS[0])
}

pub fn normalize_avatar(id: &str) -> &'static str {
    avatar_def(id).id
}

pub fn next_avatar(taken: &[String]) -> &'static str {
    AVATARS.iter().find(|a| !taken.iter().any(|t| t == a.id)).unwrap_or(&AVATARS[taken.len() % AVATARS.len()]).id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_legacy_and_unknown_avatars() {
        assert_eq!(normalize_avatar("cat"), "pip");
        assert_eq!(normalize_avatar("lagoon"), "lagoon");
        assert_eq!(normalize_avatar("unknown-id"), "aurora");
        assert_eq!(next_avatar(&["aurora".into()]), "ember");
    }
}
