//! Offline hybrid retrieval. The Navec vocabulary is sorted and product-quantized.
//! Only vectors for words present in the user's index or query are unpacked.
use super::*;
use rust_stemmers::{Algorithm, Stemmer};
use std::sync::OnceLock;

const DIM: usize = 300;
const WORDS: usize = 500002;
const BLOCKS: usize = 100;
type Vector = [f32; DIM];
struct Model {
    vocab: String,
    offsets: Vec<usize>,
    codes: Vec<f32>,
    pq: Vec<u8>,
}
static MODEL: OnceLock<Option<Model>> = OnceLock::new();
fn folder() -> PathBuf {
    let assets = std::env::current_exe()
        .unwrap_or_default()
        .with_file_name("assets")
        .join("memory");
    if cfg!(debug_assertions) && !assets.join("pq.bin").is_file() {
        return Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/memory");
    }
    assets
}
pub(super) fn available() -> bool {
    MODEL.get().map(Option::is_some).unwrap_or_else(|| {
        folder().join("pq.bin").is_file() && folder().join("vocab.bin").is_file()
    })
}
fn model() -> Option<&'static Model> {
    MODEL.get_or_init(Model::open).as_ref()
}
impl Model {
    fn open() -> Option<Self> {
        let dir = folder();
        let pq = fs::read(dir.join("pq.bin")).ok()?;
        let start = 16 + WORDS * BLOCKS;
        if pq.len() != start + 256 * DIM * 4
            || pq[..16] != [WORDS as u32, 300, 100, 256].map(u32::to_le_bytes).concat()
        {
            return None;
        }
        let codes = pq[start..]
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(File::open(dir.join("vocab.bin")).ok()?)
            .take(20_000_000)
            .read_to_end(&mut raw)
            .ok()?;
        let vocab = String::from_utf8(raw.get(4 + 4 * WORDS..)?.to_vec()).ok()?;
        let offsets: Vec<_> = std::iter::once(0)
            .chain(vocab.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        if offsets.len() != WORDS {
            return None;
        }
        Some(Self {
            vocab,
            offsets,
            codes,
            pq,
        })
    }
    fn vector(&self, word: &str) -> Option<Vector> {
        let i = self.offsets[..WORDS - 2]
            .binary_search_by(|&offset| self.vocab[offset..].split_once('\n').unwrap().0.cmp(word))
            .ok()?;
        let mut v = [0.; DIM];
        let pos = 16 + i * BLOCKS;
        for (j, &idx) in self.pq[pos..pos + BLOCKS].iter().enumerate() {
            let c = 3 * (256 * j + idx as usize);
            v[3 * j..3 * j + 3].copy_from_slice(&self.codes[c..c + 3]);
        }
        normalize(v)
    }
}
fn normalize(mut v: Vector) -> Option<Vector> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm < 1e-6 || !norm.is_finite() {
        return None;
    }
    for x in &mut v {
        *x /= norm
    }
    Some(v)
}
fn stem(s: &str) -> String {
    static RU: OnceLock<Stemmer> = OnceLock::new();
    RU.get_or_init(|| Stemmer::create(Algorithm::Russian))
        .stem(s)
        .into_owned()
}
// Snowball keeps fleeting vowels in singular forms (замок/замка, певец/певца).
// Extra keys affect retrieval only, never the identity of people or graph nodes.
fn variants(s: &str) -> Option<String> {
    for (ending, short) in [("ок", "к"), ("ек", "к"), ("ец", "ц"), ("ень", "н")] {
        if let Some(prefix) = s.strip_suffix(ending) {
            if prefix.chars().count() >= 3
                && prefix.ends_with(|c| "бвгджзклмнпрстфхцчшщ".contains(c))
            {
                return Some(format!("{prefix}{short}"));
            }
        }
    }
    None
}
fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| {
        w.chars().count() >= 3
            && !matches!(
                *w,
                "это"
                    | "кто"
                    | "что"
                    | "как"
                    | "где"
                    | "или"
                    | "для"
                    | "про"
                    | "меня"
                    | "мой"
                    | "моя"
                    | "мне"
                    | "его"
                    | "она"
                    | "мои"
                    | "есть"
                    | "какая"
                    | "какой"
                    | "каком"
                    | "моей"
                    | "моего"
                    | "какие"
                    | "чем"
                    | "кем"
                    | "сейчас"
                    | "обычно"
                    | "пользователь"
                    | "расскажи"
                    | "помнишь"
                    | "такой"
                    | "зовут"
                    | "the"
                    | "and"
                    | "who"
                    | "what"
                    | "how"
                    | "you"
                    | "are"
                    | "for"
            )
    })
}
pub(super) fn signature(text: &str) -> String {
    let lower = text.to_lowercase().replace('ё', "е");
    let keys: Vec<_> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| match w {
            "я" | "пользователь" => "пользователь".into(),
            "предпочитаю" | "предпочитает" => "предпочитает".into(),
            _ => stem(w),
        })
        .collect();
    keys.join(" ")
}
#[derive(Default)]
struct Terms {
    stems: HashSet<String>,
    vector: Option<Box<Vector>>,
}
impl Terms {
    fn new(raw: &str, semantic: bool) -> Self {
        let text = raw.to_lowercase().replace('ё', "е");
        let mut sum = [0.; DIM];
        let mut stems = HashSet::new();
        for word in words(&text) {
            let key = stem(word);
            if let Some(v) = variants(&key) {
                stems.insert(v);
            }
            if !stems.insert(key) {
                continue;
            }
            if semantic && stems.len() <= 100 {
                if let Some(vec) = model().and_then(|m| m.vector(word)) {
                    for (x, y) in sum.iter_mut().zip(vec) {
                        *x += y
                    }
                }
            }
        }
        Self {
            stems,
            vector: normalize(sum).map(Box::new),
        }
    }
    fn hits(&self, other: &Self) -> usize {
        self.stems.intersection(&other.stems).count()
    }
    fn cosine(&self, other: &Self) -> f32 {
        match (&self.vector, &other.vector) {
            (Some(a), Some(b)) => a.iter().zip(b.iter()).map(|(x, y)| x * y).sum(),
            _ => 0.,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Intent {
    General,
    Name,
    Interests,
    Plans,
    Topic,
}

// Broad self-questions have no useful keyword in common with the stored details.
fn intent(query: &str) -> Intent {
    let lower = query.to_lowercase().replace('ё', "е");
    let words: Vec<_> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let contains = |list: &[&str]| words.iter().any(|w| list.contains(w));
    let phrase = |a: &str, b: &str| words.windows(2).any(|p| p == [a, b]);
    let about = phrase("обо", "мне")
        || phrase("о", "мне")
        || phrase("про", "меня")
        || phrase("about", "me");
    let personal = about || contains(&["я", "меня", "мои", "моих", "мой", "мне", "моя", "my"]);
    if (phrase("меня", "зовут") || phrase("зовут", "меня") || phrase("мое", "имя"))
        && (query.contains('?') || contains(&["как", "какое", "помнишь", "напомни", "назови"]))
    {
        return Intent::Name;
    }
    // Without a personal pronoun only accept complete recall questions.
    // "Что ты помнишь о Риме?" should still search for Rome.
    if matches!(
        words.as_slice(),
        ["что", "у", "тебя", "в", "памяти"]
            | ["что", "в", "памяти"]
            | ["что", "в", "графе", "памяти"]
            | ["что", "в", "твоем", "графе", "памяти"]
            | ["что", "у", "тебя", "в", "графе", "памяти"]
            | [
                "что",
                "хранится" | "записано" | "сохранено",
                "в",
                "графе",
                "памяти"
            ]
            | ["покажи", "граф", "памяти"]
            | ["какие", "факты", "ты", "помнишь" | "запомнила" | "запомнил"]
            | ["что", "ты", "помнишь" | "запомнила" | "запомнил"]
    ) {
        return Intent::General;
    }
    if !personal {
        return Intent::Topic;
    }
    if contains(&[
        "интересы",
        "интересах",
        "увлечения",
        "увлечениях",
        "хобби",
        "увлекаюсь",
        "интересуюсь",
        "нравится",
        "люблю",
        "предпочтения",
        "interests",
        "hobbies",
    ]) && (query.contains('?')
        || contains(&[
            "что",
            "чем",
            "какие",
            "напомни",
            "расскажи",
            "перечисли",
            "мои",
        ]))
    {
        return Intent::Interests;
    }
    if contains(&[
        "планы",
        "планах",
        "планирую",
        "собираюсь",
        "поездки",
        "командировки",
    ]) && (query.contains('?') || contains(&["расскажи", "напомни", "куда", "какие"]))
    {
        return Intent::Plans;
    }
    if (about
        && contains(&[
            "что",
            "знаешь",
            "известно",
            "запомнила",
            "запомнил",
            "помнишь",
            "сохранила",
            "сохранено",
            "памяти",
            "память",
            "вспомни",
            "перечисли",
            "покажи",
            "расскажи",
            "факты",
            "фактов",
            "информация",
            "данные",
            "сведения",
            "know",
            "remember",
            "tell",
        ]))
        || phrase("кто", "я")
        || phrase("опиши", "меня")
        || phrase("мой", "профиль")
        || phrase("мои", "данные")
        || phrase("мои", "факты")
    {
        return Intent::General;
    }
    Intent::Topic
}
fn is_user(n: &Node) -> bool {
    matches!(
        n.name.trim().to_lowercase().as_str(),
        "пользователь" | "я" | "user"
    )
}

fn matches_profile(intent: Intent, text: &str) -> bool {
    let terms: &[&str] = match intent {
        Intent::Name => &[
            "имя",
            "зовут",
            "называй меня",
            "называть меня",
            "обращаться ко мне",
        ],
        Intent::Interests => &["интерес", "люби", "люблю", "увлек", "предпочит", "нравит"],
        Intent::Plans => &["план", "собира", "хочет", "намер"],
        Intent::General => return true,
        Intent::Topic => return false,
    };
    let lower = text.to_lowercase();
    terms.iter().any(|term| lower.contains(term))
}

fn matches_fact(intent: Intent, name: &str) -> bool {
    if intent != Intent::Name {
        return matches_profile(intent, name);
    }
    let lower = name.to_lowercase().replace('ё', "е");
    [
        "меня зовут",
        "мое имя",
        "имя пользователя",
        "пользователя зовут",
        "называй меня",
        "называть меня",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
}

pub(super) struct Search {
    nodes: Vec<(Terms, Terms, Terms)>,
    links: Vec<Terms>,
    archived_only: HashSet<Uuid>,
}
impl Search {
    pub fn build(data: &Snapshot) -> Self {
        let semantic = data.settings.semantic;
        let mut archived_only: HashSet<_> = data
            .links
            .iter()
            .filter(|e| e.ended > 0)
            .flat_map(|e| [e.from, e.to])
            .collect();
        for e in data.links.iter().filter(|e| e.ended == 0) {
            archived_only.remove(&e.from);
            archived_only.remove(&e.to);
        }
        Self {
            archived_only,
            nodes: data
                .nodes
                .iter()
                .map(|n| {
                    (
                        Terms::new(&format!("{} {}", n.name, n.aliases), semantic),
                        Terms::new(&n.note, semantic),
                        Terms::new(&n.topics, semantic),
                    )
                })
                .collect(),
            links: data
                .links
                .iter()
                .map(|e| Terms::new(&e.label, false))
                .collect(),
        }
    }
    pub fn ranked(&self, m: &Memory, query: &str) -> Vec<NodeIndex> {
        let settings = &m.data.settings;
        let now = chrono::Utc::now().timestamp();
        let intent = intent(query);
        let q = Terms::new(query, settings.semantic);
        let node = |i: NodeIndex| &m.data.nodes[m.graph[i]];
        let allowed = |n: &Node| {
            !n.muted
                && !(n.confirmed > 0 && !n.pinned && self.archived_only.contains(&n.id))
                && (n.pinned || (n.importance >= settings.minimum && !n.expired(settings, now)))
        };
        let mut scores = HashMap::<NodeIndex, i32>::new();
        let mut queue = VecDeque::new();
        let mut relations = HashMap::new();
        let mut profile = HashMap::<NodeIndex, i32>::new();
        for edge in m.graph.edge_indices() {
            let (a, b) = m.graph.edge_endpoints(edge).unwrap();
            if !allowed(node(a)) || !allowed(node(b)) {
                continue;
            }
            if intent != Intent::Topic && (is_user(node(a)) || is_user(node(b))) {
                let (root, other) = if is_user(node(a)) { (a, b) } else { (b, a) };
                let label = &m.data.links[m.graph[edge]].label;
                let relevant = matches_profile(intent, label)
                    || (intent == Intent::Interests && node(other).kind == "interest");
                if relevant {
                    profile.insert(root, 2400);
                    profile.insert(other, 1900);
                }
            }
            let count = self.links[m.graph[edge]].hits(&q);
            if count > 0 {
                for i in [a, b] {
                    *relations.entry(i).or_insert(0) += count as i32;
                }
            }
        }
        let mut semantic = Vec::new();
        for i in m.graph.node_indices() {
            let n = node(i);
            if !allowed(n) {
                continue;
            }
            let (title, note, topics) = &self.nodes[m.graph[i]];
            let standalone = m.graph.neighbors_undirected(i).next().is_none();
            if intent == Intent::Name && is_user(n) {
                profile.insert(i, 2400);
            } else if standalone
                && ((intent == Intent::General
                    && (is_user(n) || matches!(n.kind.as_str(), "interest" | "project" | "event")))
                    || (n.kind == "fact" && matches_fact(intent, &n.name))
                    || (intent == Intent::Interests && n.kind == "interest"))
            {
                profile.insert(i, 1950);
            }
            if let Some(&score) = profile.get(&i) {
                scores.insert(i, if n.pinned { 100000 } else { score });
                continue;
            }
            let direct = (title.hits(&q) * 6 + note.hits(&q) * 2 + topics.hits(&q) * 3) as i32
                + relations.get(&i).copied().unwrap_or_default().min(3) * 2;
            if direct > 0 || n.pinned {
                scores.insert(
                    i,
                    if n.pinned {
                        100000
                    } else {
                        1000 + 100 * direct
                    },
                );
                if direct > 0 {
                    queue.push_back((i, 0))
                }
            } else if settings.semantic && intent == Intent::Topic {
                let sim = title.cosine(&q).max(note.cosine(&q)).max(topics.cosine(&q));
                if sim >= 0.48 {
                    semantic.push(((sim * 1000.) as i32, i))
                }
            }
        }
        semantic.sort_by_key(|&(score, i)| (std::cmp::Reverse(score), i));
        for (sim, i) in semantic.into_iter().take(3) {
            scores.insert(i, sim);
            queue.push_back((i, 0));
        }
        while let Some((i, d)) = queue.pop_front() {
            // A match on one personal relation must not pull in every other user preference.
            if d >= settings.depth || is_user(node(i)) {
                continue;
            }
            for j in m.graph.neighbors_undirected(i) {
                if !allowed(node(j)) {
                    continue;
                }
                if let std::collections::hash_map::Entry::Vacant(slot) = scores.entry(j) {
                    slot.insert(400 - 100 * d as i32);
                    queue.push_back((j, d + 1));
                }
            }
        }
        let mut ordered: Vec<_> = scores.into_iter().collect();
        ordered
            .sort_by_key(|&(i, score)| (std::cmp::Reverse(score + node(i).importance as i32), i));
        ordered.into_iter().map(|(i, _)| i).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn russian_inflections() {
        for (lhs, rhs) in [
            ("напиток", "напитков"),
            ("сестра", "сестры"),
            ("певец", "певца"),
            ("переулок", "переулке"),
            ("Лада", "Лады"),
            ("дневник", "дневником"),
        ] {
            let a = Terms::new(lhs, false);
            let b = Terms::new(rhs, false);
            assert!(a.hits(&b) > 0, "{:?} != {:?}", a.stems, b.stems);
        }
    }

    #[test]
    fn local_embeddings_find_synonyms_without_lexical_overlap() {
        if !available() {
            return;
        }
        let a = Terms::new("автомобиль", true);
        let b = Terms::new("машина", true);
        assert_eq!(a.hits(&b), 0);
        assert!(a.cosine(&b) > 0.6);
        assert!(a.cosine(&Terms::new("чай", true)) < 0.48);
        assert!(Terms::new("врач", true).cosine(&Terms::new("доктор", true)) >= 0.48);
    }
}
