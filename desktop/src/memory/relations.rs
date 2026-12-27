//! Canonical orientation is part of the relation identity. Keep unknown labels intact.
use super::*;
pub(super) fn canonical(raw: &str) -> (String, bool) {
    let label = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .replace('ё', "е");
    let (label, reverse) = match label.as_str() {
        "живет в"
        | "живет"
        | "проживает в"
        | "проживает"
        | "место жительства"
        | "переехал в"
        | "переехала в"
        | "lives in"
        | "lives_in" => ("живёт в", false),
        "работает в" | "работает у" | "место работы" | "работодатель компании" | "works_at" => {
            ("работает в", false)
        }
        "занимает должность" | "работает как" | "должность" => {
            ("должность", false)
        }
        "имеет сестру" | "моя сестра" | "сестрой является" => {
            ("сестра", true)
        }
        "сестра" | "сестра пользователя" | "является сестрой" | "сестра для" | "sister_of" => {
            ("сестра", false)
        }
        "имеет брата" | "мой брат" => ("брат", true),
        "брат" | "является братом" | "brother_of" => ("брат", false),
        "дружит с" | "друг" | "подруга" | "друзья" | "friend_of" => {
            ("дружит с", false)
        }
        "владелец питомца"
        | "имеет питомца"
        | "хозяин питомца"
        | "хозяйка питомца"
        | "владеет питомцем"
        | "держит собаку"
        | "имеет собаку"
        | "владеет собакой"
        | "owns_pet" => ("владеет питомцем", false),
        "питомец" | "питомец у" | "питомец пользователя" | "является питомцем" | "pet_of" => {
            ("владеет питомцем", true)
        }
        "язык программирования"
        | "написан на"
        | "разрабатывается на"
        | "разрабатывается на языке"
        | "written_in" => ("написан на", false),
        "создает проект" | "разрабатывает проект" | "разрабатывает" | "создает" | "develops" => {
            ("разрабатывает", false)
        }
        "предпочитает" | "предпочтение" | "prefers" => {
            ("предпочитает", false)
        }
        "порода" | "породы" | "порода собаки" => ("порода", false),
        _ => return (raw.trim().to_owned(), false),
    };
    (label.into(), reverse)
}

pub(super) fn exclusive(label: &str) -> bool {
    matches!(label, "живёт в" | "работает в" | "должность" | "порода")
}
pub(super) fn identity(from: Uuid, to: Uuid, label: &str) -> (Uuid, Uuid, String) {
    let (normalized, reverse) = canonical(label);
    let normalized = normalized.to_lowercase().replace('ё', "е");
    let label = normalized.trim_end_matches(" по кличке").trim();
    let swap = if label == "дружит с" {
        from > to
    } else {
        reverse
    };
    let (from, to) = if swap { (to, from) } else { (from, to) };
    (from, to, label.into())
}

// Only explicit user action can reconcile conflicts in older, manually maintained graphs.
pub(super) fn tidy(mut d: Snapshot) -> Snapshot {
    let mut seen = HashSet::new();
    let mut latest = HashSet::new();
    let now = chrono::Utc::now().timestamp();
    for link in d.links.iter_mut().rev().filter(|l| l.ended == 0) {
        let key = identity(link.from, link.to, &link.label);
        let canonical = canonical(&link.label).0;
        if !seen.insert(key.clone())
            || (exclusive(&canonical) && !latest.insert((key.0, canonical)))
        {
            link.ended = now;
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equivalent_edges_and_direction() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        assert_eq!(identity(a, b, "имеет сестру"), identity(b, a, "сестра"));
        assert_eq!(identity(a, b, "работает у"), identity(a, b, "работает в"));
        assert_eq!(identity(a, b, "подруга"), identity(b, a, "дружит с"));
        assert_eq!(
            identity(a, b, "владеет корги по кличке"),
            identity(a, b, "владеет корги")
        );
        assert_ne!(identity(a, b, "родитель"), identity(b, a, "родитель"));
    }
}
