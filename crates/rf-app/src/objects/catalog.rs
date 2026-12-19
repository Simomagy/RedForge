//! The Assets panel's categories and search, from `categories.txt`: which
//! category an archetype is in (the words of its name, else its ytyp), and
//! what a search looks for besides what was typed (synonyms, Italian words,
//! the categories named so, the words a typo was close to).

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

use aho_corasick::{AhoCorasick, MatchKind};

/// The rules: see the file's header for how they're written.
const RULES: &str = include_str!("categories.txt");

/// No subcategory: "Other".
pub const NONE: u16 = u16::MAX;

/// The panel's top choice: where an archetype is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    /// `levels/rdr3/props` and the rest.
    Props,
    /// Interiors (MLO) and the pieces of `levels/rdr3/interiors`.
    Interiors,
    /// The map's own pieces: `levels/rdr3/terrain` and `levels/rdr3/area`.
    Map,
    /// The project's files.
    Project,
}

impl Section {
    pub const ALL: [Section; 4] = [Section::Props, Section::Interiors, Section::Map, Section::Project];

    /// An archetype's, from its ytyp's path in lowercase.
    pub fn of(ytyp_path: &str, is_mlo: bool, from_project: bool) -> Section {
        if from_project {
            Section::Project
        } else if is_mlo || ytyp_path.contains("/interiors/") {
            Section::Interiors
        } else if ytyp_path.contains("/terrain/") || ytyp_path.contains("/area/") {
            Section::Map
        } else {
            Section::Props
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Section::Props => "Props",
            Section::Interiors => "Interiors",
            Section::Map => "Map",
            Section::Project => "Project",
        }
    }

    /// Which rules' categories it uses, in the order its tree shows them.
    fn rules(self) -> &'static [Rules] {
        match self {
            Section::Props => &[Rules::Props],
            Section::Interiors => &[Rules::Interiors, Rules::Props],
            Section::Project => &[Rules::Props, Rules::Interiors],
            Section::Map => &[Rules::Map],
        }
    }
}

/// A part of the rules file (`== props ==`...).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rules {
    Props,
    Interiors,
    Map,
}

/// Where things go, as a category says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Indoors,
    Outdoors,
}

pub struct Group {
    pub name: String,
    rules: Rules,
    pub place: Option<Place>,
    /// Shown only with the terrain tiles and the LOD.
    pub hidden: bool,
    /// Its words win over longer ones.
    first: bool,
    /// Into [`Catalog::subs`].
    pub subs: Range<u16>,
}

pub struct Sub {
    pub name: String,
    /// Into [`Catalog::groups`].
    pub group: u16,
    place: Option<Place>,
    /// 1 for `(first)`, 2 for `(first)` in a hidden category (a LOD of a
    /// station's decal is a LOD), else 0.
    rank: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Sub(u16),
    /// A word that only keeps shorter ones from being found inside it.
    Block,
}

/// How a ytyp is named in a rule (`@...`).
#[derive(Clone)]
enum YtypRule {
    Stem(String),
    StartsWith(String),
    EndsWith(String),
    PathHas(String),
}

impl YtypRule {
    fn parse(s: &str) -> YtypRule {
        if s.contains('/') {
            YtypRule::PathHas(s.to_owned())
        } else if let Some(rest) = s.strip_prefix('*') {
            YtypRule::EndsWith(rest.to_owned())
        } else if let Some(rest) = s.strip_suffix('*') {
            YtypRule::StartsWith(rest.to_owned())
        } else {
            YtypRule::Stem(s.to_owned())
        }
    }

    fn matches(&self, path: &str, stem: &str) -> bool {
        match self {
            YtypRule::Stem(s) => stem == s,
            YtypRule::StartsWith(s) => stem.starts_with(s.as_str()),
            YtypRule::EndsWith(s) => stem.ends_with(s.as_str()),
            YtypRule::PathHas(s) => path.contains(s.as_str()),
        }
    }
}

/// The words of a section's categories, ready to be looked for in names.
struct Matcher {
    /// Words found anywhere, and the blocking ones.
    anywhere: AhoCorasick,
    targets: Vec<Target>,
    /// Short words and `word=`: a whole part of a name, or the start or end
    /// of one; and the longest of them.
    affix: HashMap<String, Target>,
    affix_len: usize,
    ytyps: Vec<(YtypRule, u16)>,
    /// By subcategory: its words win over those of a lower rank, however
    /// long (see [`Sub::rank`]).
    rank: Vec<u8>,
}

/// The words of a rule, as written: `chair`, `lod=`, `slod*`.
#[derive(Default)]
struct Words {
    anywhere: Vec<(String, Target)>,
    affix: Vec<(String, Target)>,
    ytyps: Vec<(YtypRule, u16)>,
}

impl Words {
    fn add(&mut self, word: &str, target: Target) {
        if let Some(w) = word.strip_suffix('=') {
            self.affix.push((w.to_owned(), target));
        } else if let Some(w) = word.strip_suffix('*') {
            self.anywhere.push((w.to_owned(), target));
        } else if word.len() >= 5 {
            self.anywhere.push((word.to_owned(), target));
        } else {
            self.affix.push((word.to_owned(), target));
        }
    }

    /// The matcher of these words and the blocking ones; a word that is both
    /// a category's and a blocking one is the category's.
    fn matcher(&self, blocks: &[String], rank: &[u8]) -> Matcher {
        let mut anywhere: Vec<(String, Target)> = Vec::new();
        let mut seen = HashSet::new();
        for (w, t) in &self.anywhere {
            if seen.insert(w.clone()) {
                anywhere.push((w.clone(), *t));
            }
        }
        let words: HashSet<&str> = self.anywhere.iter().chain(&self.affix).map(|(w, _)| w.as_str()).collect();
        for b in blocks {
            if !words.contains(b.as_str()) && seen.insert(b.clone()) {
                anywhere.push((b.clone(), Target::Block));
            }
        }
        let mut affix = HashMap::new();
        for (w, t) in &self.affix {
            affix.entry(w.clone()).or_insert(*t);
        }
        Matcher {
            anywhere: AhoCorasick::builder()
                .match_kind(MatchKind::Standard)
                .build(anywhere.iter().map(|(w, _)| w.as_str()))
                .expect("the categories' words"),
            targets: anywhere.iter().map(|(_, t)| *t).collect(),
            affix_len: self.affix.iter().map(|(w, _)| w.len()).max().unwrap_or(0),
            affix,
            ytyps: self.ytyps.clone(),
            rank: rank.to_vec(),
        }
    }
}

/// The letters of a name between `_`, digits and the rest.
fn parts(name: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let b = name.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < b.len() && !b[i].is_ascii_alphabetic() {
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_alphabetic() {
            i += 1;
        }
        Some(start..i)
    })
}

/// A part without the "x" that ends most names (p_cot01x's "x" is a part of
/// its own; p_chairx's isn't).
fn core(part: &str) -> &str {
    match part.strip_suffix('x') {
        Some(c) if c.len() >= 3 => c,
        _ => part,
    }
}

impl Matcher {
    /// The subcategory of a name in lowercase, from its words: the one of
    /// the highest rank, the longest of those, the first of those as long.
    fn find(&self, name: &str) -> Option<u16> {
        let mut found: Vec<(Range<usize>, Target)> = Vec::new();
        for m in self.anywhere.find_overlapping_iter(name) {
            found.push((m.start()..m.end(), self.targets[m.pattern().as_usize()]));
        }
        for r in parts(name) {
            let part = &name[r.clone()];
            let core = core(part);
            for w in [part, core] {
                if let Some(t) = self.affix.get(w) {
                    found.push((r.start..r.start + w.len(), *t));
                }
            }
            for l in 1..=self.affix_len.min(part.len().saturating_sub(1)) {
                if let Some(t) = self.affix.get(&part[..l]) {
                    found.push((r.start..r.start + l, *t));
                }
                if let Some(t) = self.affix.get(&part[part.len() - l..]) {
                    found.push((r.end - l..r.end, *t));
                }
                if core.len() < part.len()
                    && l < core.len()
                    && let Some(t) = self.affix.get(&core[core.len() - l..])
                {
                    found.push((r.start + core.len() - l..r.start + core.len(), *t));
                }
            }
        }
        let blocks: Vec<&Range<usize>> = found.iter().filter(|(_, t)| *t == Target::Block).map(|(r, _)| r).collect();
        found
            .iter()
            .filter_map(|(r, t)| match t {
                Target::Sub(s) => Some((r, *s)),
                Target::Block => None,
            })
            .filter(|(r, _)| !blocks.iter().any(|b| b.start <= r.start && r.end <= b.end && b.len() > r.len()))
            .max_by_key(|(r, s)| {
                (self.rank.get(*s as usize).copied().unwrap_or(0), r.len(), std::cmp::Reverse(r.start))
            })
            .map(|(_, s)| s)
    }

    fn ytyp(&self, path: &str, stem: &str) -> Option<u16> {
        self.ytyps.iter().find(|(r, _)| r.matches(path, stem)).map(|(_, s)| *s)
    }
}

/// What a typed word makes the search look for.
#[derive(Debug, Default)]
pub struct Word {
    /// As typed, in lowercase: found anywhere in the names (and the ytyps').
    pub raw: String,
    /// Synonyms, translations and the words a typo was close to, found in the
    /// names as the categories' words are.
    pub terms: Vec<String>,
    /// The categories and subcategories named so.
    pub groups: Vec<u16>,
    pub subs: Vec<u16>,
}

/// A search: every word must match.
#[derive(Debug, Default)]
pub struct Query {
    pub words: Vec<Word>,
    /// Finds the raw words and the terms (pattern `i` is `patterns[i]`).
    finder: Option<AhoCorasick>,
    /// (word, is a raw word, short: only at a part's start or end).
    patterns: Vec<(usize, bool, bool)>,
}

/// How well a name matched a word, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hit {
    /// The word as typed is in the name.
    Name,
    /// A synonym or a translation is, or the ytyp has the word.
    Term,
    /// It's in a category named so.
    Category,
}

impl Query {
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// What it looks for besides the words typed (their plurals aside):
    /// synonyms, translations, the categories named so (but not "Chairs"
    /// after "chair").
    pub fn also(&self, catalog: &Catalog) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        // One word, maybe in the plural.
        let same = |a: &str, b: &str| {
            let b = singulars(&b.to_lowercase());
            singulars(&a.to_lowercase()).iter().any(|f| b.contains(f))
        };
        let mut add = |t: &str| {
            if !out.iter().any(|o| same(o, t)) && !self.words.iter().any(|w| same(&w.raw, t)) {
                out.push(t.to_owned());
            }
        };
        for w in &self.words {
            for t in &w.terms {
                add(t);
            }
            for &g in &w.groups {
                add(&catalog.groups[g as usize].name);
            }
            for &s in &w.subs {
                add(&catalog.subs[s as usize].name);
            }
        }
        out
    }

    /// How well a name (in lowercase) with its ytyp's name and its category
    /// matches every word (the worst of the words), or `None`.
    pub fn hit(&self, catalog: &Catalog, name: &str, ytyp: &str, sub: u16) -> Option<Hit> {
        let finder = self.finder.as_ref()?;
        let mut best = vec![None::<Hit>; self.words.len()];
        let better = |best: &mut [Option<Hit>], w: usize, h: Hit| {
            if best[w].is_none_or(|b| h < b) {
                best[w] = Some(h);
            }
        };
        for m in finder.find_overlapping_iter(name) {
            let (w, raw, short) = self.patterns[m.pattern().as_usize()];
            if short && !at_part_edge(name, m.start(), m.end()) {
                continue;
            }
            better(&mut best, w, if raw { Hit::Name } else { Hit::Term });
        }
        let group = catalog.subs.get(sub as usize).map(|s| s.group);
        for (i, word) in self.words.iter().enumerate() {
            if best[i].is_none() && word.raw.len() >= 3 && ytyp.contains(word.raw.as_str()) {
                better(&mut best, i, Hit::Term);
            }
            if best[i].is_none() && (word.subs.contains(&sub) || group.is_some_and(|g| word.groups.contains(&g))) {
                better(&mut best, i, Hit::Category);
            }
        }
        best.iter().try_fold(Hit::Name, |worst, h| h.map(|h| worst.max(h)))
    }
}

/// Whether `start..end` of a name starts or ends one of its parts.
fn at_part_edge(name: &str, start: usize, end: usize) -> bool {
    let b = name.as_bytes();
    let letter = |i: usize| b.get(i).is_some_and(|c| c.is_ascii_alphabetic());
    let before = start > 0 && letter(start - 1);
    // A part's last "x" doesn't count (p_cot01x, p_mugx).
    let after = letter(end) && !(b[end] == b'x' && !letter(end + 1));
    !before || !after
}

pub struct Catalog {
    pub groups: Vec<Group>,
    pub subs: Vec<Sub>,
    props: Matcher,
    interiors: Matcher,
    map: Matcher,
    /// A word (and a phrase: "sacco a pelo") and what else it looks for.
    search: HashMap<String, Vec<String>>,
    /// The search's words without their last vowel ("sedi" for sedia and
    /// sedie): Italian plurals.
    stems: HashMap<String, String>,
    phrases: Vec<String>,
    /// Every word the rules know, for typos.
    vocabulary: Vec<String>,
    known: HashSet<String>,
    /// Where the interiors themselves go (`(mlo)`).
    mlo: u16,
}

pub static CATALOG: LazyLock<Catalog> = LazyLock::new(|| Catalog::parse(RULES));

impl Catalog {
    fn parse(text: &str) -> Catalog {
        let mut groups: Vec<Group> = Vec::new();
        let mut subs: Vec<Sub> = Vec::new();
        let mut words: [Words; 3] = Default::default();
        let mut blocks: Vec<String> = Vec::new();
        let mut search: HashMap<String, Vec<String>> = HashMap::new();
        let mut part: Option<Rules> = None;
        let mut in_search = false;
        let mut vocabulary: HashSet<String> = HashSet::new();
        let mut mlo = NONE;
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if let Some(name) = line.strip_prefix("==").and_then(|l| l.strip_suffix("==")) {
                in_search = false;
                part = match name.trim() {
                    "props" => Some(Rules::Props),
                    "interiors" => Some(Rules::Interiors),
                    "map" => Some(Rules::Map),
                    "search" => {
                        in_search = true;
                        None
                    }
                    other => panic!("categories.txt: no part {other}"),
                };
                continue;
            }
            if let Some(rest) = line.strip_prefix("!:") {
                blocks.extend(rest.split_whitespace().map(str::to_owned));
                continue;
            }
            if in_search {
                let (key, values) = line.split_once(':').expect("categories.txt: a search line without ':'");
                let key = key.trim().to_lowercase();
                vocabulary.insert(key.clone());
                let values: Vec<String> = values.split_whitespace().map(str::to_lowercase).collect();
                vocabulary.extend(values.iter().cloned());
                search.entry(key).or_default().extend(values);
                continue;
            }
            let rules = part.expect("categories.txt: a category before the first == part ==");
            if let Some(head) = line.strip_prefix('[') {
                let (name, tags) = head.split_once(']').expect("categories.txt: a [Category] without ']'");
                let start = subs.len() as u16;
                groups.push(Group {
                    name: name.trim().to_owned(),
                    rules,
                    place: place(tags),
                    hidden: tags.contains("hidden"),
                    first: tags.contains("first"),
                    subs: start..start,
                });
                continue;
            }
            let (head, list) = line.split_once(':').expect("categories.txt: a subcategory without ':'");
            let group = groups.len().checked_sub(1).expect("categories.txt: a subcategory before its [Category]");
            let (name, tags) = head.split_once('(').map_or((head, ""), |(n, t)| (n, t));
            let sub = subs.len() as u16;
            if tags.contains("mlo") {
                mlo = sub;
            }
            subs.push(Sub {
                name: name.trim().to_owned(),
                group: group as u16,
                place: place(tags),
                rank: match (tags.contains("first") || groups[group].first, groups[group].hidden) {
                    (true, true) => 2,
                    (true, false) => 1,
                    (false, _) => 0,
                },
            });
            groups[group].subs.end = sub + 1;
            let w = &mut words[rules as usize];
            for word in list.split_whitespace() {
                if let Some(y) = word.strip_prefix('@') {
                    w.ytyps.push((YtypRule::parse(y), sub));
                } else {
                    w.add(word, Target::Sub(sub));
                    vocabulary.insert(word.trim_end_matches(['=', '*']).to_owned());
                }
            }
        }
        for g in &groups {
            vocabulary.extend(label_words(&g.name));
        }
        for s in &subs {
            vocabulary.extend(label_words(&s.name));
        }
        // The interiors' pieces get the props' words too.
        let mut interiors = Words::default();
        for w in [&words[Rules::Props as usize], &words[Rules::Interiors as usize]] {
            interiors.anywhere.extend(w.anywhere.iter().cloned());
            interiors.affix.extend(w.affix.iter().cloned());
            interiors.ytyps.extend(w.ytyps.iter().cloned());
        }
        let stems =
            search.keys().filter_map(|k| italian_stem(k).map(|s| (s.to_owned(), k.clone()))).collect::<HashMap<_, _>>();
        let mut phrases: Vec<String> = search.keys().filter(|k| k.contains(' ')).cloned().collect();
        phrases.sort_by_key(|p| std::cmp::Reverse(p.len()));
        let mut list: Vec<String> = vocabulary.iter().filter(|w| !w.contains(' ') && w.len() >= 3).cloned().collect();
        list.sort();
        let rank: Vec<u8> = subs.iter().map(|s| s.rank).collect();
        Catalog {
            mlo,
            props: words[Rules::Props as usize].matcher(&blocks, &rank),
            interiors: interiors.matcher(&blocks, &rank),
            map: words[Rules::Map as usize].matcher(&blocks, &rank),
            groups,
            subs,
            search,
            stems,
            phrases,
            known: vocabulary,
            vocabulary: list,
        }
    }

    /// The categories a section's tree shows, in order.
    pub fn groups_of(&self, section: Section) -> impl Iterator<Item = u16> + '_ {
        section
            .rules()
            .iter()
            .flat_map(move |r| (0..self.groups.len() as u16).filter(move |&g| self.groups[g as usize].rules == *r))
    }

    /// Where an interior itself (an MLO archetype) goes.
    pub fn mlo(&self) -> u16 {
        self.mlo
    }

    /// An archetype's subcategory, from its name and its ytyp's path (both
    /// in lowercase); [`NONE`] when nothing says.
    pub fn classify(&self, section: Section, name: &str, ytyp_path: &str) -> u16 {
        let m = match section {
            Section::Props => &self.props,
            Section::Interiors | Section::Project => &self.interiors,
            Section::Map => &self.map,
        };
        let stem = file_stem(ytyp_path);
        m.find(name).or_else(|| m.ytyp(ytyp_path, stem)).unwrap_or(NONE)
    }

    pub fn group_of(&self, sub: u16) -> Option<&Group> {
        self.subs.get(sub as usize).map(|s| &self.groups[s.group as usize])
    }

    /// Where a subcategory's things go: its own, else its category's.
    pub fn place(&self, sub: u16) -> Option<Place> {
        let s = self.subs.get(sub as usize)?;
        s.place.or(self.groups[s.group as usize].place)
    }

    pub fn hidden(&self, sub: u16) -> bool {
        self.group_of(sub).is_some_and(|g| g.hidden)
    }

    /// "Furniture › Chairs".
    pub fn path(&self, sub: u16) -> String {
        match self.subs.get(sub as usize) {
            Some(s) => format!("{} › {}", self.groups[s.group as usize].name, s.name),
            None => "Other".to_owned(),
        }
    }

    /// What a search looks for.
    pub fn query(&self, text: &str) -> Query {
        let mut text = format!(" {} ", text.to_lowercase());
        let mut typed: Vec<String> = Vec::new();
        for p in &self.phrases {
            let spaced = format!(" {p} ");
            while let Some(i) = text.find(&spaced) {
                text.replace_range(i..i + spaced.len(), " ");
                typed.push(p.clone());
            }
        }
        typed.extend(text.split_whitespace().map(str::to_owned));
        let mut q = Query::default();
        for raw in typed {
            let raw = raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '_').to_owned();
            if raw.is_empty() {
                continue;
            }
            q.words.push(self.word(raw));
        }
        let mut patterns: Vec<String> = Vec::new();
        for (i, w) in q.words.iter().enumerate() {
            if !w.raw.contains(' ') {
                patterns.push(w.raw.clone());
                q.patterns.push((i, true, false));
            }
            for t in &w.terms {
                patterns.push(t.clone());
                q.patterns.push((i, false, t.len() < 5));
            }
        }
        if !q.words.is_empty() {
            q.finder = AhoCorasick::builder().match_kind(MatchKind::Standard).build(&patterns).ok();
        }
        q
    }

    fn word(&self, raw: String) -> Word {
        let forms = singulars(&raw);
        let mut terms: Vec<String> = Vec::new();
        let push = |t: &str, terms: &mut Vec<String>| {
            if t != raw && !terms.iter().any(|x| x == t) {
                terms.push(t.to_owned());
            }
        };
        for f in &forms {
            push(f, &mut terms);
        }
        let mut keys: Vec<&str> = Vec::new();
        for f in &forms {
            if self.search.contains_key(f.as_str()) {
                keys.push(f);
            } else if let Some(k) =
                self.stems.get(f.as_str()).or_else(|| italian_stem(f).and_then(|s| self.stems.get(s)))
            {
                keys.push(k);
            }
        }
        let known = forms.iter().any(|f| self.known.contains(f.as_str())) || !keys.is_empty();
        if !known && raw.len() >= 4 {
            for near in self.near(&raw) {
                push(near, &mut terms);
                if self.search.contains_key(near) {
                    keys.push(near);
                }
            }
        }
        for k in keys {
            for t in &self.search[k] {
                push(t, &mut terms);
            }
        }
        // The categories named by the word, or by what it stands for.
        let mut groups = Vec::new();
        let mut subs = Vec::new();
        let names: Vec<&str> = forms.iter().map(String::as_str).chain(terms.iter().map(String::as_str)).collect();
        let prefix = !known && raw.len() >= 4;
        let names_it = |label: &str| {
            label_words(label).iter().any(|l| {
                let l_one = singulars(l);
                names.iter().any(|n| l_one.iter().any(|s| s == n)) || (prefix && l.starts_with(raw.as_str()))
            })
        };
        for (i, g) in self.groups.iter().enumerate() {
            if names_it(&g.name) {
                groups.push(i as u16);
            }
        }
        for (i, s) in self.subs.iter().enumerate() {
            if names_it(&s.name) {
                subs.push(i as u16);
            }
        }
        Word { raw, terms, groups, subs }
    }

    /// The words the rules know that a typo is close to.
    fn near(&self, word: &str) -> Vec<&str> {
        let most = if word.len() >= 8 { 2 } else { 1 };
        let mut found: Vec<(usize, &str)> = self
            .vocabulary
            .iter()
            .filter(|v| v.len().abs_diff(word.len()) <= most)
            .filter_map(|v| {
                let d = distance(word, v);
                (d <= most).then_some((d, v.as_str()))
            })
            .collect();
        found.sort();
        found.into_iter().take(6).map(|(_, v)| v).collect()
    }
}

fn place(tags: &str) -> Option<Place> {
    if tags.contains("indoors") {
        Some(Place::Indoors)
    } else if tags.contains("outdoors") {
        Some(Place::Outdoors)
    } else {
        None
    }
}

/// A category's name as words to search: "Cabinets and wardrobes" →
/// cabinets, wardrobes.
fn label_words(label: &str) -> Vec<String> {
    label.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() >= 3 && *w != "and").map(str::to_lowercase).collect()
}

/// A word and its singulars: chairs → chair, benches → bench, shelves →
/// shelf, candies → candy.
fn singulars(word: &str) -> Vec<String> {
    let mut out = vec![word.to_owned()];
    let mut add = |w: String| {
        if w.len() >= 2 && !out.contains(&w) {
            out.push(w);
        }
    };
    if let Some(s) = word.strip_suffix("ies") {
        add(format!("{s}y"));
    }
    if let Some(s) = word.strip_suffix("ves") {
        add(format!("{s}f"));
        add(format!("{s}fe"));
    }
    if let Some(s) = word.strip_suffix("es") {
        add(s.to_owned());
    }
    if let Some(s) = word.strip_suffix('s')
        && !word.ends_with("ss")
    {
        add(s.to_owned());
    }
    out
}

/// An Italian word without its last vowel, for its plural: sedia, sedie →
/// sedi. `None` for short words.
fn italian_stem(word: &str) -> Option<&str> {
    (word.len() >= 5 && !word.contains(' ')).then(|| word.strip_suffix(['a', 'e', 'i', 'o'])).flatten()
}

/// A file name without its folder and extension.
pub fn file_stem(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}

/// Optimal string alignment distance (Damerau-Levenshtein with adjacent
/// swaps): typos.
fn distance(a: &str, b: &str) -> usize {
    let a = a.as_bytes();
    let b = b.as_bytes();
    let w = b.len() + 1;
    let mut d = vec![0usize; (a.len() + 1) * w];
    for i in 0..=a.len() {
        d[i * w] = i;
    }
    for (j, first) in d[..w].iter_mut().enumerate() {
        *first = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[(i - 1) * w + j] + 1).min(d[i * w + j - 1] + 1).min(d[(i - 1) * w + j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[(i - 2) * w + j - 2] + 1);
            }
            d[i * w + j] = v;
        }
    }
    d[a.len() * w + b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub_of(section: Section, name: &str, ytyp: &str) -> String {
        CATALOG.path(CATALOG.classify(section, name, ytyp))
    }

    fn props(name: &str) -> String {
        sub_of(Section::Props, name, "levels_3.rpf/levels/rdr3/props/generic/p_test.rpf/p_test.ytyp")
    }

    #[test]
    fn rules_parse() {
        let c = &*CATALOG;
        assert!(c.groups.len() > 20);
        assert!(c.subs.len() > 100);
        for g in &c.groups {
            assert!(!g.subs.is_empty(), "{} has no subcategories", g.name);
        }
        assert!(c.groups_of(Section::Props).count() > 15);
        assert!(c.groups_of(Section::Map).all(|g| c.groups[g as usize].rules == Rules::Map));
        // The interiors' own categories first, the interiors themselves at the top.
        let first = c.groups_of(Section::Interiors).next().unwrap();
        assert_eq!(c.groups[first as usize].name, "Whole interiors");
        assert_eq!(c.path(c.mlo()), "Whole interiors › MLO interiors");
    }

    #[test]
    fn names_give_categories() {
        assert_eq!(props("p_bistrochair01x"), "Furniture › Chairs");
        assert_eq!(props("p_chair04x"), "Furniture › Chairs");
        assert_eq!(props("p_bed01x"), "Furniture › Beds");
        assert_eq!(props("p_bedking02x"), "Furniture › Beds");
        assert_eq!(props("p_cot01x"), "Furniture › Beds");
        assert_eq!(props("p_bedrollopen01x"), "Camp › Bedrolls");
        assert_eq!(props("p_lampstanding07x"), "Lighting › Lamps");
        assert_eq!(props("p_chandelier22x"), "Lighting › Chandeliers");
        assert_eq!(props("p_drysink01x"), "Kitchen and dining › Sinks and iceboxes");
        assert_eq!(props("p_brasstray01x"), "Kitchen and dining › Tableware");
        assert_eq!(props("p_doornbfrench1a_x"), "Building parts › Doors and gates");
        assert_eq!(props("p_crate06bx"), "Containers › Crates");
        assert_eq!(props("p_fencewhite01x"), "Building parts › Fences and railings");
        assert_eq!(props("p_gravestone08ax"), "Religion and death › Graves and tombs");
    }

    #[test]
    fn longer_words_block_shorter_ones() {
        // "rack" in track, "pot" in depot, "table" in stable.
        assert_ne!(props("mp001_p_mp_track_wide01"), "Furniture › Shelves and racks");
        assert_ne!(props("p_win_valdepot01x"), "Kitchen and dining › Cookware");
        assert_ne!(props("p_app_stablepost01x"), "Furniture › Tables");
        assert_eq!(props("p_candle04x"), "Lighting › Candles");
        // "pan" in pane, "ice" in office and rice, "fur" in furniture, "corn" in corner.
        assert_ne!(props("p_win_jts_clean3pane01x"), "Kitchen and dining › Cookware");
        assert_eq!(props("p_oliveoilrice01x"), "Food and drink › Pantry goods");
        let interiors = |n: &str| sub_of(Section::Interiors, n, "x/levels/rdr3/interiors/a/a.ytyp");
        assert_eq!(interiors("the_ticketoffice_int"), "Interior pieces › Shells and rooms");
        assert_eq!(interiors("can_manor_int"), "Interior pieces › Shells and rooms");
        assert_ne!(interiors("eme_sal_furniture"), "Hunting and animals › Pelts and skins");
        assert_ne!(interiors("col_cabin_int_corner"), "Food and drink › Fruit and vegetables");
    }

    #[test]
    fn first_words_win() {
        // Longer words lose to "(first)" ones: shotgun ammo is ammo, a LOD
        // of a bank is a LOD, a hotel's decal a decal.
        assert_eq!(props("s_inv_shotgunammo01x"), "Weapons and ammo › Ammo");
        assert_eq!(props("metal-0-iron_rough_01"), "Effects and materials › Materials");
        let map = |n: &str| sub_of(Section::Map, n, "x/levels/rdr3/area/a/a.ytyp");
        assert_eq!(map("val_bank_int_lod"), "LOD › LOD models");
        assert_eq!(map("bla_hotel_decal"), "Decals and effects › Decals");
        assert_eq!(map("rstu_96_99_rails_lod_174"), "LOD › LOD models");
        assert_eq!(map("val_vfx_rain_aucyard_stables"), "Decals and effects › Effects");
    }

    #[test]
    fn map_pieces() {
        let map = |n: &str| sub_of(Section::Map, n, "x/levels/rdr3/area/a/a.ytyp");
        assert_eq!(map("rstu_3_6_ra_rrcross_008"), "Roads, rails and cables › Rails");
        assert_eq!(map("l_05__junction_a"), "Roads, rails and cables › Roads");
        assert_eq!(map("smb_kudzu_big01_006"), "Nature › Trees and plants");
        assert_eq!(map("new_boats_shp_03_hull"), "Vehicles › Boats and wagons");
        assert_eq!(map("mfr_04_fence"), "Buildings › Walls and fences");
        assert_eq!(map("cor_01_debris_02"), "Details and clutter › Details and clutter");
        assert_eq!(map("adl_emitterdummy_donotdelete03"), "LOD › Helpers and occluders");
        // Glue and the outer tiles go with the terrain.
        assert_eq!(map("bla_bank01x01_glue"), "Terrain tiles › Terrain tiles");
        let out = sub_of(Section::Map, "out_c_01_hd_07", "x/levels/rdr3/terrain/out_c_01_strm.ytyp");
        assert_eq!(out, "Terrain tiles › Terrain tiles");
    }

    #[test]
    fn ytyps_decide_when_names_dont() {
        let p = |y: &str| sub_of(Section::Props, "p_qqqq01x", y);
        assert_eq!(p("x/levels/rdr3/props/generic/p_seating.rpf/p_seating.ytyp"), "Furniture › Chairs");
        assert_eq!(
            p("x/levels/rdr3/props/structure/p_colt_frags.rpf/p_colt_frags.ytyp"),
            "Building parts › Structures"
        );
        assert_eq!(p("x/levels/rdr3/props/vegetation/rdr_rock_dakota.ytyp"), "Nature › Rocks and stones");
        assert_eq!(p("x/levels/rdr3/props/generic/p_unknown.ytyp"), "Other");
    }

    #[test]
    fn sections_and_map() {
        assert_eq!(Section::of("levels_7.rpf/levels/rdr3/terrain/x/y.ytyp", false, false), Section::Map);
        assert_eq!(Section::of("levels_3.rpf/levels/rdr3/interiors/a/b.ytyp", false, false), Section::Interiors);
        assert_eq!(Section::of("levels_3.rpf/levels/rdr3/props/a/b.ytyp", true, false), Section::Interiors);
        assert_eq!(Section::of("levels_3.rpf/levels/rdr3/props/a/b.ytyp", false, false), Section::Props);
        assert_eq!(Section::of("/home/me/project/b.ytyp", false, true), Section::Project);
        let map =
            |n: &str| sub_of(Section::Map, n, "levels_7.rpf/levels/rdr3/terrain/t/t_lod_combine_metadata_001.ytyp");
        assert_eq!(map("r_09__hd_0_1_-1"), "Terrain tiles › Terrain tiles");
        assert_eq!(map("y_03__slod1_2_-2_1"), "Terrain tiles › Terrain tiles");
        assert_eq!(map("rho_02_shutters1_lod"), "LOD › LOD models");
        assert_eq!(map("cvb_01_church_small"), "Buildings › Shops and town");
        assert!(CATALOG.hidden(CATALOG.classify(Section::Map, "r_09__hd_0_1_-1", "")));
    }

    fn hits(q: &str, name: &str) -> Option<Hit> {
        let c = &*CATALOG;
        let sub = c.classify(Section::Props, name, "");
        c.query(q).hit(c, name, "p_test", sub)
    }

    #[test]
    fn search_by_meaning() {
        // As typed, then synonyms, then the category.
        assert_eq!(hits("chair", "p_chair04x"), Some(Hit::Name));
        assert_eq!(hits("chairs", "p_chair04x"), Some(Hit::Term));
        assert_eq!(hits("seat", "p_sofa01x"), Some(Hit::Term));
        assert_eq!(hits("chair", "p_rockingthing01x"), None);
        assert_eq!(hits("chair", "p_stool08x"), Some(Hit::Category));
        assert_eq!(hits("furniture", "p_stool08x"), Some(Hit::Category));
        assert_eq!(hits("light", "p_chandelier22x"), Some(Hit::Term));
        // Italian, plurals too.
        assert_eq!(hits("sedia", "p_chair04x"), Some(Hit::Term));
        assert_eq!(hits("sedie", "p_chair04x"), Some(Hit::Term));
        assert_eq!(hits("botte", "p_barrel05x"), Some(Hit::Term));
        assert_eq!(hits("lampade", "p_lamp22x"), Some(Hit::Term));
        assert_eq!(hits("sacco a pelo", "p_bedrollopen01x"), Some(Hit::Term));
        // Typos.
        assert_eq!(hits("chiar", "p_chair04x"), Some(Hit::Term));
        assert_eq!(hits("lantren", "p_lantern08x"), Some(Hit::Term));
        // Every word must match.
        assert_eq!(hits("kitchen chair", "p_chair04x"), None);
        assert_eq!(hits("chair 04", "p_chair04x"), Some(Hit::Name));
        // Short synonyms only at a part's start or end: "pew" isn't in "spewing".
        assert_eq!(hits("seat", "p_spewing01x"), None);
        assert_eq!(hits("seat", "p_pew01x"), Some(Hit::Term));
        // What it also looks for, once each: not "Chairs" after "chair", nor
        // "chairs" itself.
        let c = &*CATALOG;
        assert_eq!(c.query("sedia").also(c), ["chair"]);
        assert!(!c.query("chairs").also(c).iter().any(|a| a.eq_ignore_ascii_case("chair")));
    }

    #[test]
    fn words() {
        assert_eq!(singulars("shelves"), ["shelves", "shelf", "shelfe", "shelv", "shelve"]);
        assert!(singulars("candies").contains(&"candy".to_owned()));
        assert_eq!(singulars("glass"), ["glass"]);
        assert_eq!(italian_stem("sedia"), Some("sedi"));
        assert_eq!(italian_stem("letto"), Some("lett"));
        assert_eq!(italian_stem("tea"), None);
        assert_eq!(distance("chiar", "chair"), 1);
        assert_eq!(distance("lantren", "lantern"), 1);
        assert_eq!(distance("kitten", "sitting"), 3);
        assert!(at_part_edge("p_pew01x", 2, 5));
        assert!(at_part_edge("p_mugx", 2, 5));
        assert!(!at_part_edge("p_spewing01x", 3, 6));
        assert_eq!(file_stem("a/b/c_props.ytyp"), "c_props");
    }
}

/// On the game's own archetypes (with `REDFORGE_GAME_DIR`): how many get a
/// category. `REDFORGE_CATALOG_DUMP=<file>` writes every name with its
/// category there, to read through.
#[cfg(test)]
mod game_tests {
    use std::collections::HashMap;
    use std::io::Write;
    use std::path::Path;

    use rf_formats::hash::HashIndex;
    use rf_formats::rpf8::{Rpf8FileSystem, Rpf8Keys};
    use rf_game::{Archetype, GameData};

    use super::*;

    #[test]
    fn game_archetypes_get_categories() {
        let Ok(dir) = std::env::var("REDFORGE_GAME_DIR") else { return };
        let strings = HashIndex::new();
        strings.load_file(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rdr2/strings.txt")).unwrap();
        let fs = Rpf8FileSystem::open(Path::new(&dir), Rpf8Keys::from_game_folder(Path::new(&dir)).unwrap(), &strings)
            .unwrap();
        let data = GameData::load(&fs, &strings);
        let c = &*CATALOG;
        let t = std::time::Instant::now();
        let mut counts: HashMap<Section, (usize, usize)> = HashMap::new();
        let mut dump = std::env::var("REDFORGE_CATALOG_DUMP").ok().map(|p| std::fs::File::create(p).unwrap());
        for a in data.archetypes.values() {
            let Some(name) = strings.get(a.name) else { continue };
            let name = name.to_lowercase();
            let path = fs.path(a.ytyp).to_lowercase();
            let section = Section::of(&path, a.class == Archetype::MLO_CLASS, false);
            let sub = c.classify(section, &name, &path);
            let n = counts.entry(section).or_default();
            n.0 += 1;
            n.1 += usize::from(sub != NONE);
            if let Some(f) = dump.as_mut() {
                writeln!(f, "{}\t{}\t{name}\t{}", section.label(), c.path(sub), file_stem(&path)).unwrap();
            }
        }
        let elapsed = t.elapsed();
        for (s, (all, known)) in &counts {
            println!("{}: {known} of {all} ({:.1}%)", s.label(), 100.0 * *known as f64 / *all as f64);
        }
        println!("classified in {elapsed:.2?}");
        let (all, known) = counts[&Section::Props];
        assert!(known as f64 / all as f64 > 0.9, "props: {known} of {all}");
    }
}
