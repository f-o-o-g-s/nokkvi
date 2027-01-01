//! Smart-playlist criteria domain model — the typed view over the raw
//! `rules` JSON carried on [`crate::types::playlist::Playlist::rules`].
//!
//! Pinned against `reference-navidrome/model/criteria/*` (fields.go,
//! json.go, operators.go, sort.go) and `persistence/criteria_sql.go`. Every
//! server behavior relied on here is cited at the point of use; re-verify
//! the pins on server-version bumps.
//!
//! ## Round-trip contract
//!
//! `SmartRules::parse(&value)` followed by `to_value()` with NO edits in
//! between MUST reproduce the input `serde_json::Value` exactly (Value
//! equality — key order is irrelevant to `Value`). Everything the typed
//! model doesn't understand is preserved verbatim: unknown top-level keys
//! ride in [`SmartRules::extra`], unknown operators become
//! [`CriteriaNode::Unknown`], the raw sort string and the legacy top-level
//! `order` key survive untouched until the user EDITS the sort (the one
//! deliberate canonicalization point — [`SmartRules::edit_sort`]).

use std::collections::HashMap;

use serde_json::{Map, Value};

// =========================================================================
// Operators
// =========================================================================

/// The 17 server operators — a CLOSED enum pinned to
/// `model/criteria/json.go` `unmarshalExpression` (keys are lowercased on
/// parse there, so matching is case-insensitive; the canonical wire
/// spelling comes from `operators.go` `marshalExpression` calls). There is
/// NO `notInTheRange` (an nsp.py phantom the server never accepted).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleOperator {
    Is,
    IsNot,
    Gt,
    Lt,
    Before,
    After,
    Contains,
    NotContains,
    StartsWith,
    EndsWith,
    InTheRange,
    InTheLast,
    NotInTheLast,
    InPlaylist,
    NotInPlaylist,
    IsMissing,
    IsPresent,
}

/// What kind of value editor a rule row renders — resolved from the
/// operator AND the field's class (dates flip scalar shapes to date
/// shapes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueShape {
    /// Free text input.
    Text,
    /// Numeric input.
    Number,
    /// `YYYY-MM-DD` date input with immediate format validation.
    Date,
    /// Two numeric inputs (`inTheRange` on number fields).
    Pair,
    /// Two text inputs (`inTheRange` on text fields, tags and roles).
    TextPair,
    /// Two date inputs (`inTheRange` on date fields).
    DatePair,
    /// Number + a literal "days" suffix (`inTheLast`/`notInTheLast`).
    Days,
    /// Playlist sub-picker (`inPlaylist`/`notInPlaylist`).
    PlaylistRef,
    /// On/Off pills (boolean fields under is/isNot).
    Toggle,
    /// The unary presence ops — value is the field name flagged `true`.
    FieldFlag,
}

impl RuleOperator {
    /// Render-order list (the Trawl `const ALL` pattern) — Left/Right value
    /// cycling and the operator sub-picker both walk this.
    pub const ALL: [RuleOperator; 17] = [
        RuleOperator::Is,
        RuleOperator::IsNot,
        RuleOperator::Contains,
        RuleOperator::NotContains,
        RuleOperator::StartsWith,
        RuleOperator::EndsWith,
        RuleOperator::Gt,
        RuleOperator::Lt,
        RuleOperator::InTheRange,
        RuleOperator::Before,
        RuleOperator::After,
        RuleOperator::InTheLast,
        RuleOperator::NotInTheLast,
        RuleOperator::InPlaylist,
        RuleOperator::NotInPlaylist,
        RuleOperator::IsMissing,
        RuleOperator::IsPresent,
    ];

    /// The canonical wire spelling (`marshalExpression` names).
    pub fn wire_key(self) -> &'static str {
        match self {
            RuleOperator::Is => "is",
            RuleOperator::IsNot => "isNot",
            RuleOperator::Gt => "gt",
            RuleOperator::Lt => "lt",
            RuleOperator::Before => "before",
            RuleOperator::After => "after",
            RuleOperator::Contains => "contains",
            RuleOperator::NotContains => "notContains",
            RuleOperator::StartsWith => "startsWith",
            RuleOperator::EndsWith => "endsWith",
            RuleOperator::InTheRange => "inTheRange",
            RuleOperator::InTheLast => "inTheLast",
            RuleOperator::NotInTheLast => "notInTheLast",
            RuleOperator::InPlaylist => "inPlaylist",
            RuleOperator::NotInPlaylist => "notInPlaylist",
            RuleOperator::IsMissing => "isMissing",
            RuleOperator::IsPresent => "isPresent",
        }
    }

    /// Parse an operator key the way the server does: lowercased.
    pub fn from_wire_key(key: &str) -> Option<Self> {
        Some(match key.to_lowercase().as_str() {
            "is" => RuleOperator::Is,
            "isnot" => RuleOperator::IsNot,
            "gt" => RuleOperator::Gt,
            "lt" => RuleOperator::Lt,
            "before" => RuleOperator::Before,
            "after" => RuleOperator::After,
            "contains" => RuleOperator::Contains,
            "notcontains" => RuleOperator::NotContains,
            "startswith" => RuleOperator::StartsWith,
            "endswith" => RuleOperator::EndsWith,
            "intherange" => RuleOperator::InTheRange,
            "inthelast" => RuleOperator::InTheLast,
            "notinthelast" => RuleOperator::NotInTheLast,
            "inplaylist" => RuleOperator::InPlaylist,
            "notinplaylist" => RuleOperator::NotInPlaylist,
            "ismissing" => RuleOperator::IsMissing,
            "ispresent" => RuleOperator::IsPresent,
            _ => return None,
        })
    }

    /// Human label for pickers.
    pub fn label(self) -> &'static str {
        match self {
            RuleOperator::Is => "is",
            RuleOperator::IsNot => "is not",
            RuleOperator::Gt => "is greater than",
            RuleOperator::Lt => "is less than",
            RuleOperator::Before => "is before",
            RuleOperator::After => "is after",
            RuleOperator::Contains => "contains",
            RuleOperator::NotContains => "doesn't contain",
            RuleOperator::StartsWith => "starts with",
            RuleOperator::EndsWith => "ends with",
            RuleOperator::InTheRange => "is in the range",
            RuleOperator::InTheLast => "in the last (days)",
            RuleOperator::NotInTheLast => "not in the last (days)",
            RuleOperator::InPlaylist => "is in playlist",
            RuleOperator::NotInPlaylist => "is not in playlist",
            RuleOperator::IsMissing => "is missing",
            RuleOperator::IsPresent => "is present",
        }
    }

    /// The value editor this operator wants, given the field's class.
    pub fn value_shape(self, class: FieldClass) -> ValueShape {
        match self {
            RuleOperator::Is | RuleOperator::IsNot => match class {
                FieldClass::Bool => ValueShape::Toggle,
                FieldClass::Number => ValueShape::Number,
                FieldClass::Date => ValueShape::Date,
                FieldClass::Text => ValueShape::Text,
            },
            RuleOperator::Gt | RuleOperator::Lt => match class {
                FieldClass::Date => ValueShape::Date,
                FieldClass::Text => ValueShape::Text,
                FieldClass::Number | FieldClass::Bool => ValueShape::Number,
            },
            // The server's `lt` / `gt` by another name, on any field.
            RuleOperator::Before | RuleOperator::After => match class {
                FieldClass::Date => ValueShape::Date,
                FieldClass::Text => ValueShape::Text,
                FieldClass::Number | FieldClass::Bool => ValueShape::Number,
            },
            RuleOperator::Contains
            | RuleOperator::NotContains
            | RuleOperator::StartsWith
            | RuleOperator::EndsWith => ValueShape::Text,
            RuleOperator::InTheRange => match class {
                FieldClass::Date => ValueShape::DatePair,
                FieldClass::Text => ValueShape::TextPair,
                FieldClass::Number | FieldClass::Bool => ValueShape::Pair,
            },
            RuleOperator::InTheLast | RuleOperator::NotInTheLast => ValueShape::Days,
            RuleOperator::InPlaylist | RuleOperator::NotInPlaylist => ValueShape::PlaylistRef,
            RuleOperator::IsMissing | RuleOperator::IsPresent => ValueShape::FieldFlag,
        }
    }
}

// =========================================================================
// Field registry — three tiers
// =========================================================================

/// Semantic class of a criteria field, driving value shapes and validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldClass {
    Text,
    Number,
    Date,
    Bool,
}

/// One static-column row, mirrored from
/// `reference-navidrome/model/criteria/fields.go` (`fieldMap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldDef {
    /// Canonical wire name (lowercase).
    pub name: &'static str,
    /// Picker label.
    pub label: &'static str,
    pub class: FieldClass,
    /// Mirrors fields.go `Nullable` — the presence ops are valid on this
    /// COLUMN only when true AND the server is ≥0.63 (see
    /// [`ServerCaps::nullable_column_presence_ops`]).
    pub nullable: bool,
    /// Minimum server version floor for this field, compared against
    /// `ServerCaps.version` in `validate_leaf`. `None` = present since the
    /// 0.61 rules-via-REST floor. The field set is NOT stable across
    /// versions: `codec`/`missing`/`samplerate`/`rg*` arrived in 0.62.0 and
    /// the `replaygain_*` aliases in 0.63.0 — offering them to an older
    /// server saves the rule then permanently-empties the playlist (D5), so
    /// they carry a floor.
    pub min_server: Option<(u32, u32, u32)>,
}

impl FieldDef {
    /// The date columns that hold a moment (fields.go `Timestamp`), not a
    /// plain date: `date`, `originaldate` and `releasedate` are the text of
    /// the file's own tag, "1994" included.
    pub fn is_timestamp(&self) -> bool {
        self.class == FieldClass::Date
            && !matches!(self.name, "date" | "originaldate" | "releasedate")
    }

    /// Whether a timestamp stays empty until the user does something: a song
    /// never played has no date in `lastplayed`, and no comparison matches
    /// it, `isNot` included.
    fn can_be_unset(&self) -> bool {
        self.is_timestamp()
            && !self.name.ends_with("dateadded")
            && !self.name.ends_with("datemodified")
    }
}

/// How an id field of Navidrome 0.66+ is matched (`criteria_sql.go`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdField {
    /// A column: `id`, `album_id`.
    Column,
    /// Looked up among the artists or genres of the song (`memberExpr`):
    /// `is` and `isNot`, and every other operator fails the refresh.
    Members,
    /// `<tag>_id`, which works as its tag does.
    Tag,
}

/// Resolve a server-registered field alias to its canonical name so the
/// class matches the server (`model/criteria/fields.go`). `albumtype` is the
/// `releasetype` tag; `recordingdate` is the scalar `date` column. Any other
/// name passes through unchanged.
pub(crate) fn resolve_field_alias(key: &str) -> &str {
    match key {
        "albumtype" => "releasetype",
        "recordingdate" => "date",
        other => other,
    }
}

const fn col(name: &'static str, label: &'static str, class: FieldClass) -> FieldDef {
    FieldDef {
        name,
        label,
        class,
        nullable: false,
        min_server: None,
    }
}

const fn col_null(name: &'static str, label: &'static str, class: FieldClass) -> FieldDef {
    FieldDef {
        name,
        label,
        class,
        nullable: true,
        min_server: None,
    }
}

/// A non-nullable column with a minimum-server-version floor — the field
/// does not exist on older servers, which would persist the rule and then
/// evaluate it to zero matches (the D5 permanently-empty class).
const fn col_since(
    name: &'static str,
    label: &'static str,
    class: FieldClass,
    min: (u32, u32, u32),
) -> FieldDef {
    FieldDef {
        name,
        label,
        class,
        nullable: false,
        min_server: Some(min),
    }
}

/// A nullable column with a minimum-server-version floor.
const fn col_null_since(
    name: &'static str,
    label: &'static str,
    class: FieldClass,
    min: (u32, u32, u32),
) -> FieldDef {
    FieldDef {
        name,
        label,
        class,
        nullable: true,
        min_server: Some(min),
    }
}

/// Tier 1: the static column fields, pinned to fields.go. `random` is a
/// sort-only pseudo-field and deliberately NOT here (it is accepted as a
/// sort key with a warning instead).
pub const STATIC_FIELDS: &[FieldDef] = &[
    col("title", "Title", FieldClass::Text),
    col_null("album", "Album", FieldClass::Text),
    col("hascoverart", "Has cover art", FieldClass::Bool),
    col("tracknumber", "Track number", FieldClass::Number),
    col("discnumber", "Disc number", FieldClass::Number),
    col("year", "Year", FieldClass::Number),
    col("date", "Recording date", FieldClass::Date),
    col("originalyear", "Original year", FieldClass::Number),
    col("originaldate", "Original date", FieldClass::Date),
    col("releaseyear", "Release year", FieldClass::Number),
    col("releasedate", "Release date", FieldClass::Date),
    col("size", "File size", FieldClass::Number),
    col("compilation", "Compilation", FieldClass::Bool),
    col_since("missing", "Missing file", FieldClass::Bool, (0, 62, 0)),
    col_null("explicitstatus", "Explicit status", FieldClass::Text),
    col("dateadded", "Date added", FieldClass::Date),
    col("datemodified", "Date modified", FieldClass::Date),
    col_null("discsubtitle", "Disc subtitle", FieldClass::Text),
    col_null("comment", "Comment", FieldClass::Text),
    col_null("lyrics", "Lyrics", FieldClass::Text),
    col_null("sorttitle", "Sort title", FieldClass::Text),
    col_null("sortalbum", "Sort album", FieldClass::Text),
    col_null("sortartist", "Sort artist", FieldClass::Text),
    col_null("sortalbumartist", "Sort album artist", FieldClass::Text),
    col_null("albumcomment", "Album comment", FieldClass::Text),
    col_null("catalognumber", "Catalog number", FieldClass::Text),
    col("filepath", "File path", FieldClass::Text),
    col("filetype", "File type", FieldClass::Text),
    col_since("codec", "Codec", FieldClass::Text, (0, 62, 0)),
    col("duration", "Duration (seconds)", FieldClass::Number),
    col("bitrate", "Bitrate", FieldClass::Number),
    col_null("bitdepth", "Bit depth", FieldClass::Number),
    col_since("samplerate", "Sample rate", FieldClass::Number, (0, 62, 0)),
    col_null("bpm", "BPM", FieldClass::Number),
    col("channels", "Channels", FieldClass::Number),
    col("loved", "Loved", FieldClass::Bool),
    col("dateloved", "Date loved", FieldClass::Date),
    col("lastplayed", "Last played", FieldClass::Date),
    col("daterated", "Date rated", FieldClass::Date),
    col("playcount", "Play count", FieldClass::Number),
    col("rating", "Rating", FieldClass::Number),
    col("averagerating", "Average rating", FieldClass::Number),
    col("albumrating", "Album rating", FieldClass::Number),
    col("albumloved", "Album loved", FieldClass::Bool),
    col("albumplaycount", "Album play count", FieldClass::Number),
    col("albumlastplayed", "Album last played", FieldClass::Date),
    col("albumdateloved", "Album date loved", FieldClass::Date),
    col("albumdaterated", "Album date rated", FieldClass::Date),
    // Album-level columns #5899 added in 0.64.0 (`album.created_at`,
    // `album.updated_at`, `album.duration`, `album.song_count`, `album.size`).
    col_since(
        "albumdateadded",
        "Album date added",
        FieldClass::Date,
        (0, 64, 0),
    ),
    col_since(
        "albumdatemodified",
        "Album date modified",
        FieldClass::Date,
        (0, 64, 0),
    ),
    col_since(
        "albumduration",
        "Album duration (seconds)",
        FieldClass::Number,
        (0, 64, 0),
    ),
    col_since(
        "albumsongcount",
        "Album song count",
        FieldClass::Number,
        (0, 64, 0),
    ),
    col_since(
        "albumsize",
        "Album size (bytes)",
        FieldClass::Number,
        (0, 64, 0),
    ),
    col("artistrating", "Artist rating", FieldClass::Number),
    col("artistloved", "Artist loved", FieldClass::Bool),
    col("artistplaycount", "Artist play count", FieldClass::Number),
    col("artistlastplayed", "Artist last played", FieldClass::Date),
    col("artistdateloved", "Artist date loved", FieldClass::Date),
    col("artistdaterated", "Artist date rated", FieldClass::Date),
    col_null("mbz_album_id", "MusicBrainz album id", FieldClass::Text),
    col_null(
        "mbz_album_artist_id",
        "MusicBrainz album-artist id",
        FieldClass::Text,
    ),
    col_null("mbz_artist_id", "MusicBrainz artist id", FieldClass::Text),
    col_null(
        "mbz_recording_id",
        "MusicBrainz recording id",
        FieldClass::Text,
    ),
    col_null(
        "mbz_release_track_id",
        "MusicBrainz release-track id",
        FieldClass::Text,
    ),
    col_null(
        "mbz_release_group_id",
        "MusicBrainz release-group id",
        FieldClass::Text,
    ),
    col_null_since(
        "rgalbumgain",
        "ReplayGain album gain",
        FieldClass::Number,
        (0, 62, 0),
    ),
    col_null_since(
        "rgalbumpeak",
        "ReplayGain album peak",
        FieldClass::Number,
        (0, 62, 0),
    ),
    col_null_since(
        "rgtrackgain",
        "ReplayGain track gain",
        FieldClass::Number,
        (0, 62, 0),
    ),
    col_null_since(
        "rgtrackpeak",
        "ReplayGain track peak",
        FieldClass::Number,
        (0, 62, 0),
    ),
    col("library_id", "Library id", FieldClass::Number),
    // Backward-compat aliases the server registers explicitly. `albumtype`
    // is deliberately NOT here — it aliases to the `releasetype` TAG
    // (`resolve_field_alias`); classifying it as a column mislabels it
    // (false Save block on presence, D5 on range). The `replaygain_*` long
    // forms were added by #5585 in 0.63.0 (the `rg*` short forms above are
    // 0.62.0) — floored so an older server doesn't save-then-empty on them.
    col_null_since(
        "replaygain_album_gain",
        "ReplayGain album gain (tag alias)",
        FieldClass::Number,
        (0, 63, 0),
    ),
    col_null_since(
        "replaygain_album_peak",
        "ReplayGain album peak (tag alias)",
        FieldClass::Number,
        (0, 63, 0),
    ),
    col_null_since(
        "replaygain_track_gain",
        "ReplayGain track gain (tag alias)",
        FieldClass::Number,
        (0, 63, 0),
    ),
    col_null_since(
        "replaygain_track_peak",
        "ReplayGain track peak (tag alias)",
        FieldClass::Number,
        (0, 63, 0),
    ),
];

/// Tier 2: the 14 artist roles, version-pinned to `model/participants.go`
/// `AllRoles`. Registered at server startup via `criteria.AddRoles`, so
/// they are always valid rule fields. `artist`/`albumartist` sit in the
/// typed picker's quick rows; the rest reach through "More fields…".
pub const ROLE_FIELDS: [&str; 14] = [
    "artist",
    "albumartist",
    "composer",
    "conductor",
    "lyricist",
    "arranger",
    "producer",
    "director",
    "engineer",
    "mixer",
    "remixer",
    "djmixer",
    "performer",
    "maincredit",
];

/// The evidence-ranked ~18 typed-picker quick rows (owner-corpus frequency
/// first, then the competitive-audit ranking). Every other whitelisted
/// field stays reachable via "More fields…" and raw JSON.
pub const PICKER_FIELDS: &[&str] = &[
    "rating",
    "playcount",
    "lastplayed",
    "genre",
    "loved",
    "dateadded",
    "daterated",
    "dateloved",
    "duration",
    "albumrating",
    "albumloved",
    "albumlastplayed",
    "title",
    "album",
    "artist",
    "albumartist",
    "year",
    "releasetype",
];

/// The sort fields the rules editor's sort cell cycles through (the corpus's
/// sort favorites). Each is a registry field or the sort-only `random`; a
/// name the server does not know would leave the sort skipped.
pub const SORT_QUICK_FIELDS: &[&str] = &[
    "playcount",
    "dateadded",
    "dateloved",
    "lastplayed",
    "rating",
    "daterated",
    "title",
    "album",
    "year",
    "duration",
    "random",
];

/// How a field name resolved against the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// A static column (tier 1).
    Column(&'static FieldDef),
    /// One of the 14 artist roles (tier 2) — multi-valued, text-class.
    Role,
    /// A runtime-discovered tag (tier 3) — multi-valued, text-class.
    Tag,
}

impl FieldKind {
    /// The class driving value shapes: roles/tags behave as text.
    pub fn class(self) -> FieldClass {
        match self {
            FieldKind::Column(def) => def.class,
            FieldKind::Role | FieldKind::Tag => FieldClass::Text,
        }
    }

    /// Whether the field is a column that holds a moment
    /// ([`FieldDef::is_timestamp`]).
    pub fn is_timestamp(self) -> bool {
        matches!(self, FieldKind::Column(def) if def.is_timestamp())
    }

    /// Multi-valued JSON fields (tags/roles) — before 0.66 `inTheRange` is
    /// rejected on these at refresh (`criteria_sql.go` `rangeExpr`).
    pub fn is_multi_valued(self) -> bool {
        matches!(self, FieldKind::Role | FieldKind::Tag)
    }
}

/// The three-tier field whitelist: static columns + roles (compile-time,
/// version-pinned) + tags discovered live via `GET /api/tag`.
#[derive(Debug, Clone, Default)]
pub struct FieldRegistry {
    /// Distinct `tagName`s from tag discovery, lowercased. Empty when
    /// discovery hasn't run or failed (validation hedges its copy then).
    pub discovered_tags: Vec<String>,
}

impl FieldRegistry {
    /// Registry with the tags every Navidrome maps by default — the
    /// pre-discovery baseline so `genre`/`mood`/`releasetype` validate even
    /// before (or without) a successful `GET /api/tag`.
    pub fn with_default_tags() -> Self {
        Self {
            // `recordingdate` is deliberately absent — it aliases to the
            // scalar `date` COLUMN (`resolve_field_alias`), not a tag;
            // listing it here mislabels it multi-valued (false "multi-value"
            // Save block on ranges, D5 on presence).
            discovered_tags: vec![
                "genre".to_owned(),
                "mood".to_owned(),
                "grouping".to_owned(),
                "releasetype".to_owned(),
                "recordlabel".to_owned(),
                "media".to_owned(),
            ],
        }
    }

    /// Merge live-discovered tag names (lowercased, deduped).
    pub fn merge_discovered_tags<I: IntoIterator<Item = String>>(&mut self, tags: I) {
        for tag in tags {
            let tag = tag.to_lowercase();
            if !self.discovered_tags.contains(&tag) {
                self.discovered_tags.push(tag);
            }
        }
    }

    /// Resolve a field name (server-style: lowercased) against the tiers.
    /// Server-registered aliases resolve to their canonical field FIRST, so
    /// the CLASS matches the server (`fields.go`): `albumtype` is the
    /// `releasetype` TAG (multi-valued — presence-ok, range-rejected), and
    /// `recordingdate` is the scalar `date` COLUMN (range-ok, presence
    /// rejected). Classifying them by their surface name mislabels both and
    /// produces false Save blocks + D5 false-negatives.
    pub fn lookup(&self, name: &str) -> Option<FieldKind> {
        let lowered = name.to_lowercase();
        let key = resolve_field_alias(&lowered);
        if let Some(def) = STATIC_FIELDS.iter().find(|d| d.name == key) {
            return Some(FieldKind::Column(def));
        }
        if ROLE_FIELDS.contains(&key) {
            return Some(FieldKind::Role);
        }
        if self.discovered_tags.iter().any(|t| t.as_str() == key) {
            return Some(FieldKind::Tag);
        }
        None
    }

    /// If `field` resolves to a TAG (directly or via an alias like
    /// `albumtype`→`releasetype`), its canonical tag name — the key into
    /// `TagDiscovery.values_by_tag`. `None` for columns and roles, whose
    /// values are free text, not a bounded library set.
    pub fn resolved_tag_name(&self, field: &str) -> Option<String> {
        let lowered = field.to_lowercase();
        match self.lookup(&lowered) {
            Some(FieldKind::Tag) => Some(resolve_field_alias(&lowered).to_owned()),
            Some(FieldKind::Column(_) | FieldKind::Role) | None => None,
        }
    }

    /// Whether presence ops (`isMissing`/`isPresent`) are valid on `name`
    /// under `caps`: tags/roles since 0.62 (0.61 knows neither operator and
    /// refuses the whole rule set); nullable columns only on ≥0.63
    /// (`criteria_sql.go` `missingExpr` — non-nullable columns are rejected
    /// by its default arm on EVERY version, and would save fine then
    /// hard-fail refresh: the D5 permanently-empty-playlist class).
    pub fn presence_ops_valid(&self, name: &str, caps: &ServerCaps) -> bool {
        if caps.version.is_some_and(|v| v < PRESENCE_OPS_SINCE) {
            return false;
        }
        match self.lookup(name) {
            Some(FieldKind::Role | FieldKind::Tag) => true,
            Some(FieldKind::Column(def)) => def.nullable && caps.nullable_column_presence_ops,
            None => false,
        }
    }

    /// Which id field of Navidrome 0.66+ `name` is, if it is one nokkvi
    /// knows and the server has them.
    fn id_field(&self, name: &str, caps: &ServerCaps) -> Option<IdField> {
        if !caps.id_fields {
            return None;
        }
        let name = name.to_lowercase();
        if matches!(name.as_str(), "id" | "album_id") {
            return Some(IdField::Column);
        }
        let base = name.strip_suffix("_id")?;
        if matches!(base, "artist" | "albumartist" | "genre") || ROLE_FIELDS.contains(&base) {
            return Some(IdField::Members);
        }
        // By the tag's own name: an alias (`albumtype`) has no id field.
        let known = self.discovered_tags.iter().any(|t| t.as_str() == base);
        known.then_some(IdField::Tag)
    }

    /// Whether the operator picker offers `op` on the field `name`: what the
    /// server would fail on, or answer with every song or none, stays out. A
    /// field nokkvi doesn't know keeps them all.
    pub fn offers_operator(&self, name: &str, op: RuleOperator, caps: &ServerCaps) -> bool {
        if let Some(id) = self.id_field(name, caps) {
            return id_field_takes(id, op);
        }
        let kind = self.lookup(name);
        match op {
            RuleOperator::InTheRange => {
                caps.tag_ranges || !kind.is_some_and(FieldKind::is_multi_valued)
            }
            RuleOperator::InTheLast | RuleOperator::NotInTheLast => {
                kind.is_none_or(|kind| kind.class() == FieldClass::Date)
            }
            RuleOperator::Contains
            | RuleOperator::NotContains
            | RuleOperator::StartsWith
            | RuleOperator::EndsWith => {
                !(caps.timestamps_are_instants && kind.is_some_and(FieldKind::is_timestamp))
            }
            RuleOperator::IsMissing | RuleOperator::IsPresent => {
                self.presence_ops_valid(name, caps)
            }
            RuleOperator::Is
            | RuleOperator::IsNot
            | RuleOperator::Gt
            | RuleOperator::Lt
            | RuleOperator::Before
            | RuleOperator::After
            | RuleOperator::InPlaylist
            | RuleOperator::NotInPlaylist => true,
        }
    }
}

/// Whether the server has an answer for `op` on an id field, rather than a
/// failed refresh.
fn id_field_takes(id: IdField, op: RuleOperator) -> bool {
    match op {
        RuleOperator::Is
        | RuleOperator::IsNot
        // These name a playlist, not the field.
        | RuleOperator::InPlaylist
        | RuleOperator::NotInPlaylist => true,
        RuleOperator::IsMissing | RuleOperator::IsPresent => id == IdField::Tag,
        RuleOperator::InTheLast | RuleOperator::NotInTheLast => id == IdField::Column,
        RuleOperator::Gt
        | RuleOperator::Lt
        | RuleOperator::Before
        | RuleOperator::After
        | RuleOperator::Contains
        | RuleOperator::NotContains
        | RuleOperator::StartsWith
        | RuleOperator::EndsWith
        | RuleOperator::InTheRange => id != IdField::Members,
    }
}

/// `isMissing` / `isPresent` came with 0.62 (`model/criteria/json.go`).
const PRESENCE_OPS_SINCE: (u32, u32, u32) = (0, 62, 0);

// =========================================================================
// Server capabilities
// =========================================================================

/// Version-derived capability flags. ALL false until a version is fetched
/// or when it is unparseable — conservative: feature-HIDDEN, never
/// feature-enabled.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ServerCaps {
    pub version: Option<(u32, u32, u32)>,
    /// Rules read/write via native REST. ≥0.61.0.
    pub rules_via_rest: bool,
    /// PUT preserves unsent columns (sent-cols diff, #5541/#5542). ≥0.62.0.
    /// 0.61 full-replaces rules on any PUT (the read-merge guard in
    /// `update_playlist` covers renames there).
    pub rules_put_preserves_unsent: bool,
    /// `PUT {"sync": false}` detaches a file-backed playlist. ≥0.62.0 —
    /// verified ABSENT in v0.61.0 (no sent-cols machinery at all).
    pub sync_via_put: bool,
    /// isMissing/isPresent on Nullable COLUMNS. ≥0.63.0 (the Nullable
    /// metadata + missingExpr arm landed there; tags/roles work since
    /// 0.62, [`PRESENCE_OPS_SINCE`]).
    pub nullable_column_presence_ops: bool,
    /// PUT with changed rules nils EvaluatedAt (rest_adapter.go:138).
    /// Shipped in v0.64.0 (commit 85132240; absent from v0.62.0 and
    /// v0.63.2, where only the CREATE-path nil exists). ≥0.64.0.
    pub put_nils_evaluated_at: bool,
    /// Per-playlist `refreshDelay` (`model/criteria/criteria.go`). Shipped
    /// in v0.64.0 with the same commit; older servers drop the key. ≥0.64.0.
    pub per_playlist_refresh_delay: bool,
    /// Playlists carry the user's star and rating: Subsonic `star` /
    /// `unstar` / `setRating` take a playlist id, the native playlist JSON
    /// returns `starred` / `rating`, and the list sorts and filters on
    /// them (`model.Playlist` embeds `Annotations`). Shipped in v0.64.0;
    /// an older server skips an unknown id on `star` and has no annotation
    /// columns to sort by. ≥0.64.0.
    pub playlist_annotations: bool,
    /// The server keeps a log of every counted play and lists it
    /// (`GET /api/scrobble`), which the History view shows. ≥0.64.0.
    pub play_log: bool,
    /// `inPlaylist` / `notInPlaylist` also take a playlist file's `path`
    /// (`criteria_sql.go` `inList`). ≥0.64.1.
    pub playlist_path_refs: bool,
    /// `inTheRange` works on tags and roles (`criteria_sql.go` `rangeExpr`).
    /// Every version before fails the refresh. ≥0.66.0.
    pub tag_ranges: bool,
    /// Timestamp columns compare as moments: a value the server can't read
    /// fails the refresh, and so does a text operator (`criteria_sql.go`
    /// `criteriaTime`, `likeExpr`). Before, they compare as text, but for a
    /// bare year, which the column turns into a number: every date is above
    /// it. ≥0.66.0.
    pub timestamps_are_instants: bool,
    /// `album_id`, `<role>_id`, `<tag>_id` and their kin are fields
    /// (`fields.go`). ≥0.66.0.
    pub id_fields: bool,
    /// `/api/song` takes `title` several times and searches for any of them.
    /// Before, a list panics in the server (`fullTextFilter`): HTTP 500, and a
    /// stack trace in its log. ≥0.66.0.
    pub title_lists: bool,
}

impl ServerCaps {
    /// Parse a Navidrome `serverVersion` string ("0.63.2", "0.63.2 (hash)",
    /// …). Garbage ⇒ `version: None` ⇒ every capability false.
    pub fn from_version_str(version: &str) -> Self {
        let Some(v) = parse_semver_prefix(version) else {
            return Self::default();
        };
        Self {
            version: Some(v),
            rules_via_rest: v >= (0, 61, 0),
            rules_put_preserves_unsent: v >= (0, 62, 0),
            sync_via_put: v >= (0, 62, 0),
            nullable_column_presence_ops: v >= (0, 63, 0),
            put_nils_evaluated_at: v >= (0, 64, 0),
            per_playlist_refresh_delay: v >= (0, 64, 0),
            playlist_annotations: v >= (0, 64, 0),
            play_log: v >= (0, 64, 0),
            playlist_path_refs: v >= (0, 64, 1),
            tag_ranges: v >= (0, 66, 0),
            timestamps_are_instants: v >= (0, 66, 0),
            id_fields: v >= (0, 66, 0),
            title_lists: v >= (0, 66, 0),
        }
    }
}

/// Extract a leading `major.minor.patch` triple from a version string,
/// tolerating a leading `v` and trailing junk (" (hash)", "-SNAPSHOT").
fn parse_semver_prefix(version: &str) -> Option<(u32, u32, u32)> {
    let trimmed = version.trim().trim_start_matches('v');
    let numeric: String = trimmed
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let mut parts = numeric.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

// =========================================================================
// The rules model
// =========================================================================

/// Top-level conjunction polarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conjunction {
    All,
    Any,
}

impl Conjunction {
    pub fn wire_key(self) -> &'static str {
        match self {
            Conjunction::All => "all",
            Conjunction::Any => "any",
        }
    }
}

/// One rule leaf: `{ "<op>": { "<field>": <value> } }`.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleLeaf {
    pub operator: RuleOperator,
    /// The operator key AS WRITTEN in the source JSON (the server matches
    /// case-insensitively) — re-emitted verbatim for round-trip fidelity.
    /// Freshly built leaves use the canonical `wire_key()`.
    pub original_key: String,
    pub field: String,
    pub value: Value,
}

impl RuleLeaf {
    pub fn new(operator: RuleOperator, field: impl Into<String>, value: Value) -> Self {
        Self {
            operator,
            original_key: operator.wire_key().to_owned(),
            field: field.into(),
            value,
        }
    }
}

/// A node in the criteria tree.
#[derive(Debug, Clone, PartialEq)]
pub enum CriteriaNode {
    Leaf(RuleLeaf),
    /// Nested conjunction — unlimited depth in the MODEL (the flat-plus-one
    /// cap is a FORM limitation, not a model one).
    Group(CriteriaGroup),
    /// Unrecognized operator key (or a malformed item) — preserved
    /// verbatim, rendered read-only, never dropped.
    Unknown(Value),
}

/// A conjunction group with its child nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct CriteriaGroup {
    pub conjunction: Conjunction,
    /// The conjunction key as written ("all"/"Any"/…) — Go's encoding/json
    /// matches struct keys case-insensitively at the top level, so parse
    /// tolerates any casing and re-emits it verbatim.
    pub original_key: String,
    pub nodes: Vec<CriteriaNode>,
}

impl CriteriaGroup {
    pub fn new(conjunction: Conjunction) -> Self {
        Self {
            conjunction,
            original_key: conjunction.wire_key().to_owned(),
            nodes: Vec::new(),
        }
    }
}

/// One sort key in the effective (typed) view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortKey {
    pub field: String,
    pub descending: bool,
}

/// The sort clause. Navidrome's real wire grammar is ONE comma-separated
/// string with optional `+`/`-` prefixes (`model/criteria/sort.go`), plus
/// a legacy top-level `order` key that inverts EVERY key when `"desc"`.
///
/// `raw` preserves the source string byte-faithfully until the user edits
/// the sort ([`SmartRules::edit_sort`] — the only canonicalization point).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SortSpec {
    /// The source `sort` string, verbatim. `None` after an edit (canonical
    /// serialization from `keys` takes over) or when absent from source.
    pub raw: Option<String>,
    /// The typed keys. For an UNEDITED spec these mirror `raw` WITHOUT the
    /// legacy-order fold (use [`SmartRules::effective_sort_keys`] for the
    /// folded view the form renders).
    pub keys: Vec<SortKey>,
}

/// Parse a sort string into keys (sort.go `OrderByFields`, minus the
/// registry drop — validation warns on unknown keys instead of dropping).
fn parse_sort_string(sort: &str) -> Vec<SortKey> {
    sort.split(',')
        .filter_map(|part| {
            let part = part.trim();
            if part.is_empty() {
                return None;
            }
            let (descending, field) = match part.strip_prefix('-') {
                Some(rest) => (true, rest.trim()),
                None => (false, part.strip_prefix('+').unwrap_or(part).trim()),
            };
            Some(SortKey {
                field: field.to_lowercase(),
                descending,
            })
        })
        .collect()
}

/// Serialize keys to the canonical order-free comma string (`-` prefixes
/// only; ascending keys go bare).
fn serialize_sort_keys(keys: &[SortKey]) -> String {
    keys.iter()
        .map(|k| {
            if k.descending {
                format!("-{}", k.field)
            } else {
                k.field.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// The typed parse of one `rules` JSON object. See the module docs for the
/// round-trip contract.
#[derive(Debug, Clone, PartialEq)]
pub struct SmartRules {
    /// The root conjunction, or `None` when the source had neither `all`
    /// nor `any` (kept absent on re-serialize until a rule is added).
    pub root: Option<CriteriaGroup>,
    /// Both `all` AND `any` present at top level — the server rejects this
    /// at decode; only reachable via raw JSON. The second group is
    /// preserved in `extra`.
    pub both_conjunctions: bool,
    pub sort: SortSpec,
    /// The legacy top-level `order` key, typed — NEVER left to the
    /// substrate. `"desc"` inverts every sort key server-side; preserved
    /// verbatim on round-trip, folded per-key only on the first sort edit.
    pub legacy_order: Option<String>,
    pub limit: Option<u64>,
    pub limit_percent: Option<u64>,
    pub offset: Option<u64>,
    /// Per-playlist `refreshDelay` (Navidrome 0.64+), typed-edited as free
    /// text in the rules form's Refresh row and checked by
    /// [`is_valid_refresh_delay`]. `None` omits the key; the preview draft
    /// never carries it ([`SmartRules::to_preview_value`]).
    pub refresh_delay: Option<String>,
    /// Every unrecognized top-level key, byte-preserved.
    pub extra: Map<String, Value>,
}

impl Default for SmartRules {
    fn default() -> Self {
        Self::new_empty()
    }
}

impl SmartRules {
    /// A fresh, empty rule set (root `all` group with no nodes — validation
    /// blocks Preview/Save until a rule lands, and `to_value` is never
    /// called on it by any network path).
    pub fn new_empty() -> Self {
        Self {
            root: Some(CriteriaGroup::new(Conjunction::All)),
            both_conjunctions: false,
            sort: SortSpec::default(),
            legacy_order: None,
            limit: None,
            limit_percent: None,
            offset: None,
            refresh_delay: None,
            extra: Map::new(),
        }
    }

    /// Parse a raw `rules` value. Infallible by design: whatever the typed
    /// model doesn't understand is preserved (`Unknown` nodes, `extra`
    /// keys) so nothing is ever dropped; validation reports the problems.
    pub fn parse(value: &Value) -> Self {
        let Some(obj) = value.as_object() else {
            // Not an object at all — preserve it wholesale under a
            // sentinel key so to_value can reproduce it.
            let mut rules = Self::new_empty();
            rules.root = None;
            if !value.is_null() {
                rules
                    .extra
                    .insert(NON_OBJECT_SENTINEL.to_owned(), value.clone());
            }
            return rules;
        };

        let mut rules = Self {
            root: None,
            both_conjunctions: false,
            sort: SortSpec::default(),
            legacy_order: None,
            limit: None,
            limit_percent: None,
            offset: None,
            refresh_delay: None,
            extra: Map::new(),
        };

        for (key, val) in obj {
            match key.to_lowercase().as_str() {
                "all" | "any" if rules.root.is_none() => {
                    rules.root = Some(parse_group(key, val));
                }
                "all" | "any" => {
                    // Second top-level conjunction — server rejects at
                    // decode. Preserve + flag for the Error diagnostic.
                    rules.both_conjunctions = true;
                    rules.extra.insert(key.clone(), val.clone());
                }
                "sort" => match val.as_str() {
                    Some(s) => {
                        rules.sort = SortSpec {
                            raw: Some(s.to_owned()),
                            keys: parse_sort_string(s),
                        };
                    }
                    None => {
                        rules.extra.insert(key.clone(), val.clone());
                    }
                },
                "order" => match val.as_str() {
                    Some(s) => rules.legacy_order = Some(s.to_owned()),
                    None => {
                        rules.extra.insert(key.clone(), val.clone());
                    }
                },
                "limit" => match val.as_u64() {
                    Some(n) => rules.limit = Some(n),
                    None => {
                        rules.extra.insert(key.clone(), val.clone());
                    }
                },
                "limitpercent" => match val.as_u64() {
                    Some(n) => rules.limit_percent = Some(n),
                    None => {
                        rules.extra.insert(key.clone(), val.clone());
                    }
                },
                "offset" => match val.as_u64() {
                    Some(n) => rules.offset = Some(n),
                    None => {
                        rules.extra.insert(key.clone(), val.clone());
                    }
                },
                "refreshdelay" => match val.as_str() {
                    Some(s) => rules.refresh_delay = Some(s.to_owned()),
                    None => {
                        rules.extra.insert(key.clone(), val.clone());
                    }
                },
                _ => {
                    rules.extra.insert(key.clone(), val.clone());
                }
            }
        }
        rules
    }

    /// Serialize back to the wire `Value`. A parse → no-edit → to_value
    /// cycle reproduces the input Value exactly (test-pinned, including
    /// `order:"desc"` un-folded and original key spellings).
    pub fn to_value(&self) -> Value {
        let mut obj = Map::new();
        if let Some(root) = &self.root
            && (!root.nodes.is_empty() || !self.extra.contains_key(NON_OBJECT_SENTINEL))
        {
            obj.insert(root.original_key.clone(), serialize_nodes(&root.nodes));
        }
        if let Some(raw) = &self.sort.raw {
            obj.insert("sort".to_owned(), Value::String(raw.clone()));
        } else if !self.sort.keys.is_empty() {
            obj.insert(
                "sort".to_owned(),
                Value::String(serialize_sort_keys(&self.sort.keys)),
            );
        }
        if let Some(order) = &self.legacy_order {
            obj.insert("order".to_owned(), Value::String(order.clone()));
        }
        if let Some(limit) = self.limit {
            obj.insert("limit".to_owned(), Value::from(limit));
        }
        if let Some(pct) = self.limit_percent {
            obj.insert("limitPercent".to_owned(), Value::from(pct));
        }
        if let Some(offset) = self.offset {
            obj.insert("offset".to_owned(), Value::from(offset));
        }
        if let Some(delay) = &self.refresh_delay {
            obj.insert("refreshDelay".to_owned(), Value::String(delay.clone()));
        }
        for (k, v) in &self.extra {
            if k == NON_OBJECT_SENTINEL {
                return v.clone();
            }
            // Preserve the source's key spelling for limitPercent /
            // refreshDelay-style keys that landed in extra unparsed.
            obj.insert(k.clone(), v.clone());
        }
        Value::Object(obj)
    }

    /// A raw `refreshDelay` riding [`Self::extra`] under any spelling
    /// `parse` matches; only a non-string value lands there.
    fn raw_refresh_delay(&self) -> Option<&Value> {
        self.extra
            .iter()
            .find(|(key, _)| is_refresh_delay_key(key))
            .map(|(_, value)| value)
    }

    /// Whether the rules carry a refresh delay in any form: the typed value
    /// or a raw key riding `extra`.
    pub fn carries_refresh_delay(&self) -> bool {
        self.refresh_delay.is_some() || self.raw_refresh_delay().is_some()
    }

    /// Set or clear the delay. Drops every raw spelling of the key from
    /// `extra` too, since `to_value` writes `extra` last and a raw `null` or
    /// number there would override the typed value.
    pub fn set_refresh_delay(&mut self, delay: Option<String>) {
        self.extra.retain(|key, _| !is_refresh_delay_key(key));
        self.refresh_delay = delay;
    }

    /// The body for the preview draft: [`Self::to_value`] minus any
    /// `refreshDelay` key, matched case-insensitively the way `parse` does
    /// (a non-string one rides `extra` under its source spelling). The delay
    /// changes no result; on the draft it would make an unchanged re-press
    /// serve rows as stale as the delay (`dispatch_re_evaluate` relies on
    /// the server's refresh window). The real Save keeps `to_value`.
    pub fn to_preview_value(&self) -> Value {
        let mut value = self.to_value();
        if let Some(obj) = value.as_object_mut() {
            obj.retain(|key, _| !is_refresh_delay_key(key));
        }
        value
    }

    /// The sort keys the FORM renders: the typed keys with the legacy
    /// `order:"desc"` fold applied (every key inverted, per sort.go).
    pub fn effective_sort_keys(&self) -> Vec<SortKey> {
        let invert = self
            .legacy_order
            .as_deref()
            .is_some_and(|o| o.trim().eq_ignore_ascii_case("desc"));
        self.sort
            .keys
            .iter()
            .map(|k| SortKey {
                field: k.field.clone(),
                descending: k.descending != invert,
            })
            .collect()
    }

    /// Replace the sort with edited keys — THE canonicalization point: the
    /// raw string is dropped, the legacy `order` is folded away (the keys
    /// passed in are the effective view), and serialization goes canonical.
    pub fn edit_sort(&mut self, keys: Vec<SortKey>) {
        self.sort = SortSpec { raw: None, keys };
        self.legacy_order = None;
    }

    /// Maximum nesting depth of the tree (0 = leaves only at root). The
    /// typed form renders depth ≤1 editable; deeper trees lock to
    /// read-only + edit-as-JSON.
    pub fn max_depth(&self) -> usize {
        fn depth(nodes: &[CriteriaNode]) -> usize {
            nodes
                .iter()
                .map(|n| match n {
                    CriteriaNode::Group(g) => 1 + depth(&g.nodes),
                    CriteriaNode::Leaf(_) | CriteriaNode::Unknown(_) => 0,
                })
                .max()
                .unwrap_or(0)
        }
        self.root.as_ref().map_or(0, |r| depth(&r.nodes))
    }
}

/// Whether a top-level rules key is `refreshDelay` under the case-insensitive
/// match `parse` applies.
fn is_refresh_delay_key(key: &str) -> bool {
    key.to_lowercase() == "refreshdelay"
}

/// Sentinel `extra` key holding a non-object source value verbatim.
const NON_OBJECT_SENTINEL: &str = "\u{0}nokkvi-non-object-rules";

fn parse_group(original_key: &str, value: &Value) -> CriteriaGroup {
    let conjunction = if original_key.to_lowercase() == "any" {
        Conjunction::Any
    } else {
        Conjunction::All
    };
    let mut group = CriteriaGroup {
        conjunction,
        original_key: original_key.to_owned(),
        nodes: Vec::new(),
    };
    let Some(items) = value.as_array() else {
        // Conjunction value isn't an array — preserve wholesale.
        group.nodes.push(CriteriaNode::Unknown(value.clone()));
        return group;
    };
    for item in items {
        group.nodes.extend(parse_item(item));
    }
    group
}

/// Parse one conjunction item. The server iterates ALL keys of each item
/// object (json.go `unmarshalConjunctionType`), so a multi-key item yields
/// multiple nodes here too.
fn parse_item(item: &Value) -> Vec<CriteriaNode> {
    let Some(obj) = item.as_object() else {
        return vec![CriteriaNode::Unknown(item.clone())];
    };
    if obj.is_empty() {
        return vec![CriteriaNode::Unknown(item.clone())];
    }
    let mut nodes = Vec::new();
    for (key, val) in obj {
        let lower = key.to_lowercase();
        if lower == "all" || lower == "any" {
            nodes.push(CriteriaNode::Group(parse_group(key, val)));
            continue;
        }
        match RuleOperator::from_wire_key(key) {
            Some(op) => {
                // The operand must be a one-field object; anything else is
                // preserved as Unknown (the server would reject it).
                let leaf = val.as_object().and_then(|fields| {
                    if fields.len() == 1 {
                        fields.iter().next().map(|(field, value)| RuleLeaf {
                            operator: op,
                            original_key: key.clone(),
                            field: field.clone(),
                            value: value.clone(),
                        })
                    } else {
                        None
                    }
                });
                match leaf {
                    Some(leaf) => nodes.push(CriteriaNode::Leaf(leaf)),
                    None => {
                        let mut single = Map::new();
                        single.insert(key.clone(), val.clone());
                        nodes.push(CriteriaNode::Unknown(Value::Object(single)));
                    }
                }
            }
            None => {
                let mut single = Map::new();
                single.insert(key.clone(), val.clone());
                nodes.push(CriteriaNode::Unknown(Value::Object(single)));
            }
        }
    }
    nodes
}

fn serialize_nodes(nodes: &[CriteriaNode]) -> Value {
    Value::Array(
        nodes
            .iter()
            .map(|node| match node {
                CriteriaNode::Leaf(leaf) => {
                    let mut inner = Map::new();
                    inner.insert(leaf.field.clone(), leaf.value.clone());
                    let mut outer = Map::new();
                    outer.insert(leaf.original_key.clone(), Value::Object(inner));
                    Value::Object(outer)
                }
                CriteriaNode::Group(group) => {
                    let mut outer = Map::new();
                    outer.insert(group.original_key.clone(), serialize_nodes(&group.nodes));
                    Value::Object(outer)
                }
                CriteriaNode::Unknown(value) => value.clone(),
            })
            .collect(),
    )
}

// =========================================================================
// Validation
// =========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Blocks Preview AND Save.
    Error,
    /// Dimmed, never blocks.
    Warning,
}

/// Where a diagnostic anchors in the form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagnosticLocation {
    /// The whole rule set (empty root, both-conjunctions, …).
    Root,
    /// A rule node, addressed by its index path from the root group.
    Rule(Vec<usize>),
    /// A sort key (index into the effective keys).
    Sort(usize),
    Limit,
    Offset,
    /// The per-playlist refresh delay (Navidrome 0.64+).
    RefreshDelay,
    /// The session's playlist-name input.
    Name,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub location: DiagnosticLocation,
    pub message: String,
}

impl Diagnostic {
    fn error(location: DiagnosticLocation, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            location,
            message: message.into(),
        }
    }

    fn warning(location: DiagnosticLocation, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            location,
            message: message.into(),
        }
    }
}

/// Everything validation needs beyond the rules themselves.
#[derive(Debug, Clone, Default)]
pub struct ValidationContext<'a> {
    pub caps: ServerCaps,
    /// The loaded playlists list as `(id, name)` — the `inPlaylist`
    /// resolution + duplicate-name source.
    pub playlists: &'a [(String, String)],
    /// FALSE until the session-open list fetch resolves. While false, the
    /// dangling-ref and duplicate-name diagnostics are SUPPRESSED — an
    /// unloaded list is empty, not stale, and "references a playlist that
    /// no longer exists" against it would be a false alarm.
    pub playlists_loaded: bool,
    /// The session target's playlist id (edit mode), for the
    /// self-reference check in [`validate`].
    pub session_target_id: Option<&'a str>,
    /// Every library the server lists for this user, the ones switched off
    /// in the picker included, for `library_id` value checks. Empty = not
    /// known yet.
    pub known_library_ids: &'a [i32],
    /// Tag discovery failed (or never ran with live data) — hedge the
    /// unknown-field copy.
    pub discovery_failed: bool,
    /// The session's playlist-name input (create AND edit) — empty blocks
    /// Save; duplicates warn.
    pub name: &'a str,
}

/// Whether a presence-op operand coerces to bool the way the server's
/// `ToBool` (`model/criteria/json.go`) does: a real bool, a
/// `strconv.ParseBool`-parseable string, or a JSON number exactly 0 or 1.
/// Anything else fails the server's `value.(bool)` assertion at refresh.
fn is_bool_coercible(v: &Value) -> bool {
    if v.is_boolean() {
        return true;
    }
    if let Some(s) = v.as_str() {
        // strconv.ParseBool's exact accepted set.
        return matches!(
            s,
            "1" | "t"
                | "T"
                | "TRUE"
                | "true"
                | "True"
                | "0"
                | "f"
                | "F"
                | "FALSE"
                | "false"
                | "False"
        );
    }
    if let Some(n) = v.as_i64() {
        return n == 0 || n == 1;
    }
    false
}

/// `YYYY-MM-DD` with real calendar bounds-checking (months 1-12, days
/// 1-31 with per-month caps; leap years honored). A malformed date saves
/// fine, then matches garbage in the server's text compare or, on a
/// timestamp column since 0.66, fails every refresh: the D5 class this
/// deterministic client check exists to stop. (No relative date forms
/// exist server-side — verified: only inTheLast/notInTheLast take day
/// counts.)
pub fn is_valid_date_literal(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<u32> { s.get(r)?.parse().ok() };
    let (Some(year), Some(month), Some(day)) = (digits(0..4), digits(5..7), digits(8..10)) else {
        return false;
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false, // not a month
    };
    (1..=max_day).contains(&day)
}

/// Whether the server reads `s` as a date: a day, or a bare year or month
/// (`1994`, `1994-05`), a text compare before 0.66 and the start of its first
/// day since. With `time_of_day` (a timestamp column) also a day with a time,
/// in the forms of `criteriaTimeLayouts` (`criteria_sql.go`); before 0.66
/// that is a text compare too, off by some hours at most.
fn is_valid_date_operand(s: &str, time_of_day: bool) -> bool {
    match s.len() {
        4 => is_valid_date_literal(&format!("{s}-01-01")),
        7 => is_valid_date_literal(&format!("{s}-01")),
        10 => is_valid_date_literal(s),
        _ => {
            time_of_day
                && s.is_char_boundary(10)
                && is_valid_date_literal(&s[..10])
                && is_valid_time_of_day(&s[10..])
        }
    }
}

/// `T15:04:05` or ` 15:04:05`, with an optional fraction and an optional
/// zone (`Z`, `+02:00`).
fn is_valid_time_of_day(s: &str) -> bool {
    let Some(rest) = s.strip_prefix(['T', ' ']) else {
        return false;
    };
    let two = |s: &str, max: u32| {
        s.len() == 2
            && s.bytes().all(|b| b.is_ascii_digit())
            && s.parse::<u32>().is_ok_and(|n| n <= max)
    };
    let clock = |s: &str| {
        let mut parts = s.split(':');
        parts.next().is_some_and(|h| two(h, 23))
            && parts.next().is_some_and(|m| two(m, 59))
            && parts.next().is_some_and(|s| two(s, 59))
            && parts.next().is_none()
    };
    let (time, zone) = match rest.find(['Z', '+', '-']) {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    let zone_ok = zone.is_empty()
        || zone == "Z"
        || zone[1..]
            .split_once(':')
            .is_some_and(|(h, m)| two(h, 23) && two(m, 59));
    let clock_ok = match time.split_once('.') {
        Some((time, fraction)) => {
            clock(time) && !fraction.is_empty() && fraction.bytes().all(|b| b.is_ascii_digit())
        }
        None => clock(time),
    };
    zone_ok && clock_ok
}

/// Refresh-delay units with their length in nanoseconds, longest spelling
/// first so `ms` wins over `m`. `w`/`d` are Navidrome's additions
/// (`utils/time.go` `ParseDuration`); the rest are Go's `time.ParseDuration`
/// units, both micro signs included.
const REFRESH_DELAY_UNITS: [(&str, f64); 10] = [
    ("ms", 1e6),
    ("us", 1e3),
    ("\u{b5}s", 1e3),
    ("\u{3bc}s", 1e3),
    ("ns", 1.0),
    ("w", 604_800e9),
    ("d", 86_400e9),
    ("h", 3_600e9),
    ("m", 60e9),
    ("s", 1e9),
];

/// Ceiling for a refresh delay's total, just under Go's `i64` nanosecond
/// overflow (~292 years); the margin absorbs float rounding in the sum.
const MAX_REFRESH_DELAY_NS: f64 = 9.2e18;

/// Whether `s` is a refresh delay Navidrome 0.64 is GUARANTEED to accept
/// with the same meaning. Deliberately stricter than the server's parser
/// (no sign, no spaces, no `.5h`, ASCII digits only): exactly `"0"`, or one
/// or more `<digits>[.<digits>]<unit>` terms back to back whose sum stays
/// below [`MAX_REFRESH_DELAY_NS`]. Every delay under ~290 years that the
/// server re-emits after normalizing (`1w2d`, `36h`, `1h30m0s`, `500ms`)
/// stays inside this subset.
pub fn is_valid_refresh_delay(s: &str) -> bool {
    if s == "0" {
        return true;
    }
    if s.is_empty() {
        return false;
    }
    let mut rest = s;
    let mut total_ns = 0.0_f64;
    while !rest.is_empty() {
        let int_len = rest.bytes().take_while(u8::is_ascii_digit).count();
        if int_len == 0 {
            return false;
        }
        let mut num_len = int_len;
        if rest[int_len..].starts_with('.') {
            let frac_len = rest[int_len + 1..]
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count();
            if frac_len == 0 {
                return false;
            }
            num_len += 1 + frac_len;
        }
        let Ok(value) = rest[..num_len].parse::<f64>() else {
            return false;
        };
        let after = &rest[num_len..];
        let Some((unit, unit_ns)) = REFRESH_DELAY_UNITS
            .iter()
            .find(|(unit, _)| after.starts_with(unit))
        else {
            return false;
        };
        total_ns += value * unit_ns;
        if !total_ns.is_finite() || total_ns >= MAX_REFRESH_DELAY_NS {
            return false;
        }
        rest = &after[unit.len()..];
    }
    true
}

/// The refresh-delay diagnostic for `rules` on a server with `caps`, if any.
/// Shared by [`validate`] and the `.nsp` import, which checks a file before
/// uploading it.
///
/// `""` is unset server-side, and so is a raw JSON `null` (Go leaves the
/// string empty). Anything else 0.64 can't parse, a non-string included,
/// fails the WHOLE rules decode there (`model/criteria/criteria.go`): an
/// Error, also on an unknown version that may be 0.64. A server KNOWN to
/// predate 0.64 re-marshals the rules through a struct without the key and
/// drops it, so there any delay only warns.
pub fn refresh_delay_diagnostic(rules: &SmartRules, caps: &ServerCaps) -> Option<Diagnostic> {
    let typed = rules.refresh_delay.as_deref().filter(|d| !d.is_empty());
    let raw = rules.raw_refresh_delay().filter(|v| !v.is_null());
    if typed.is_none() && raw.is_none() {
        return None;
    }
    let valid = raw.is_none() && typed.is_some_and(is_valid_refresh_delay);
    if caps.version.is_some() && !caps.per_playlist_refresh_delay {
        Some(Diagnostic::warning(
            DiagnosticLocation::RefreshDelay,
            "This server ignores the refresh delay (needs Navidrome 0.64+)",
        ))
    } else if !valid {
        Some(Diagnostic::error(
            DiagnosticLocation::RefreshDelay,
            "Use a duration like 90m, 12h, 1d or 1w",
        ))
    } else {
        None
    }
}

/// Validate a rule set. Errors block Preview/Save; warnings render dimmed.
pub fn validate(
    rules: &SmartRules,
    registry: &FieldRegistry,
    ctx: &ValidationContext<'_>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();

    // --- Root shape ------------------------------------------------------
    if rules.both_conjunctions {
        out.push(Diagnostic::error(
            DiagnosticLocation::Root,
            "'all' and 'any' cannot both be used at the top level — nest one inside the other",
        ));
    }
    match &rules.root {
        None => out.push(Diagnostic::error(
            DiagnosticLocation::Root,
            "No rules — add at least one",
        )),
        Some(root) if root.nodes.is_empty() => out.push(Diagnostic::error(
            DiagnosticLocation::Root,
            "No rules — add at least one",
        )),
        Some(root) => validate_nodes(&root.nodes, &mut Vec::new(), registry, ctx, &mut out),
    }

    // --- Sort -------------------------------------------------------------
    for (i, key) in rules.sort.keys.iter().enumerate() {
        // `random` sorts on every version and is no field.
        if key.field == "random" {
            continue;
        }
        if let Some(kind) = registry.lookup(&key.field) {
            if let Some((floor, _)) = below_field_floor(kind, &ctx.caps) {
                out.push(Diagnostic::warning(
                    DiagnosticLocation::Sort(i),
                    format!(
                        "'{}' needs Navidrome {}.{}.{}+ to sort by; this server skips it (title if no sort key is left)",
                        key.field, floor.0, floor.1, floor.2
                    ),
                ));
            }
        } else if !(ctx.caps.id_fields && matches!(key.field.as_str(), "id" | "album_id")) {
            out.push(Diagnostic::warning(
                DiagnosticLocation::Sort(i),
                format!(
                    "'{}' is not a sortable field on this server — the server skips it (title if no sort key is left)",
                    key.field
                ),
            ));
        }
    }

    // --- Limit / offset ---------------------------------------------------
    if let Some(pct) = rules.limit_percent
        && !(1..=100).contains(&pct)
    {
        out.push(Diagnostic::error(
            DiagnosticLocation::Limit,
            "Limit percent must be between 1 and 100",
        ));
    }
    if rules.offset.is_some() && rules.limit.is_none() && rules.limit_percent.is_none() {
        out.push(Diagnostic::warning(
            DiagnosticLocation::Offset,
            "Offset only applies together with a limit — the server ignores it otherwise",
        ));
    }
    out.extend(refresh_delay_diagnostic(rules, &ctx.caps));

    // --- Name -------------------------------------------------------------
    if ctx.name.trim().is_empty() {
        out.push(Diagnostic::error(
            DiagnosticLocation::Name,
            "Name cannot be empty",
        ));
    } else if ctx.playlists_loaded {
        let existing = ctx
            .playlists
            .iter()
            .filter(|(id, _)| Some(id.as_str()) != ctx.session_target_id)
            .map(|(_, name)| name.as_str());
        if crate::services::api::playlists::duplicate_playlist_name(ctx.name, existing).is_some() {
            out.push(Diagnostic::warning(
                DiagnosticLocation::Name,
                format!("A playlist named \"{}\" already exists", ctx.name.trim()),
            ));
        }
    }

    out
}

fn validate_nodes(
    nodes: &[CriteriaNode],
    path: &mut Vec<usize>,
    registry: &FieldRegistry,
    ctx: &ValidationContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    for (i, node) in nodes.iter().enumerate() {
        path.push(i);
        match node {
            CriteriaNode::Group(group) => {
                if group.nodes.is_empty() {
                    out.push(Diagnostic::error(
                        DiagnosticLocation::Rule(path.clone()),
                        "Empty group — add a rule or remove it",
                    ));
                } else {
                    validate_nodes(&group.nodes, path, registry, ctx, out);
                }
            }
            CriteriaNode::Leaf(leaf) => validate_leaf(leaf, path, registry, ctx, out),
            // Unknown operators from a NEWER server round-trip untouched;
            // the server that emitted them accepts them back.
            CriteriaNode::Unknown(_) => {}
        }
        path.pop();
    }
}

/// A `major.minor.patch` triple.
type Semver = (u32, u32, u32);

/// The field's `(floor, server version)` when it is a column added to
/// Navidrome after this server's KNOWN version. An unknown version is never
/// below a floor (validation stays quiet rather than guess).
fn below_field_floor(kind: FieldKind, caps: &ServerCaps) -> Option<(Semver, Semver)> {
    match kind {
        FieldKind::Column(def) => {
            let (floor, v) = (def.min_server?, caps.version?);
            (v < floor).then_some((floor, v))
        }
        FieldKind::Role | FieldKind::Tag => None,
    }
}

/// What a rule about something that isn't there comes to: "is not" and "is
/// not in playlist" hold for every song.
fn match_of_nothing(negated: bool) -> &'static str {
    if negated {
        "matches every song"
    } else {
        "matches nothing"
    }
}

/// The scalar comparison operands of a leaf: the value itself, or each entry
/// of a list or a range.
fn operands(value: &Value) -> &[Value] {
    match value {
        Value::Array(values) => values,
        one => std::slice::from_ref(one),
    }
}

/// The operand check the comparison operators share (`is` and `is not`,
/// `gt` / `lt` and their twins, and both ends of a range): a date the server
/// can read, a number on a number field.
fn operand_diagnostic(leaf: &RuleLeaf, kind: FieldKind, caps: &ServerCaps) -> Option<&'static str> {
    let values = operands(&leaf.value);
    match kind.class() {
        FieldClass::Date => {
            let timestamp = kind.is_timestamp();
            // The three text dates are "" on a song that has none, so `is ""`
            // finds those songs.
            let needs_a_date = timestamp || leaf.operator == RuleOperator::InTheRange;
            if values
                .iter()
                .any(|v| v.is_null() || (needs_a_date && v.as_str() == Some("")))
            {
                return Some("Pick a date");
            }
            let bare_year = |v: &Value| v.as_str().is_some_and(|s| s.len() == 4);
            if timestamp && !caps.timestamps_are_instants && values.iter().any(bare_year) {
                return Some("This server needs a whole date here: YYYY-MM-DD");
            }
            let readable = |v: &Value| match v {
                Value::String(s) => s.is_empty() || is_valid_date_operand(s, timestamp),
                // Compared as its text, which is a year's.
                Value::Number(_) => !timestamp,
                Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => false,
            };
            (!values.iter().all(readable))
                .then_some("Dates must be YYYY-MM-DD, or just YYYY or YYYY-MM")
        }
        FieldClass::Number => {
            let number = |v: &Value| match v {
                // A bool is stored as 0 or 1.
                Value::Number(_) | Value::Bool(_) => true,
                Value::String(s) => s.trim().parse::<f64>().is_ok_and(f64::is_finite),
                Value::Null | Value::Array(_) | Value::Object(_) => false,
            };
            (!values.iter().all(number)).then_some("Needs a number")
        }
        FieldClass::Text | FieldClass::Bool => None,
    }
}

fn validate_leaf(
    leaf: &RuleLeaf,
    path: &[usize],
    registry: &FieldRegistry,
    ctx: &ValidationContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    let location = || DiagnosticLocation::Rule(path.to_vec());
    let kind = registry.lookup(&leaf.field);

    // Playlist refs don't name a library field — their operand is
    // {"id": "<playlist-id>"}, or since 0.64.1 {"path": "<playlist file>"}.
    if matches!(
        leaf.operator,
        RuleOperator::InPlaylist | RuleOperator::NotInPlaylist
    ) {
        let given = leaf.value.as_str().unwrap_or_default();
        if leaf.field == "path" && !given.is_empty() && ctx.caps.playlist_path_refs {
            return;
        }
        if leaf.field != "id" || !leaf.value.is_string() {
            out.push(Diagnostic::error(
                location(),
                "Playlist rules need a playlist id (\"id\": \"…\")",
            ));
            return;
        }
        let id = given;
        if id.is_empty() {
            // The server fails the whole refresh on it.
            out.push(Diagnostic::error(location(), "Pick a playlist"));
        } else if Some(id) == ctx.session_target_id {
            // Through 0.64.0 refreshChildPlaylists refreshes a referenced
            // playlist with no cycle guard, so a self-reference recurses
            // without end; since 0.64.1 a visited set stops it, and the rule
            // sees a playlist already emptied for the refresh. An INDIRECT
            // cycle (A→B, B→A) can't be seen here: the list holds names, not
            // the other playlists' rules.
            out.push(Diagnostic::error(
                location(),
                "This rule references the playlist itself — pick another one",
            ));
        } else if ctx.playlists_loaded && !ctx.playlists.iter().any(|(pid, _)| pid == id) {
            let effect = match_of_nothing(leaf.operator == RuleOperator::NotInPlaylist);
            out.push(Diagnostic::warning(
                location(),
                format!("References a playlist that no longer exists — {effect}"),
            ));
        }
        return;
    }

    // Unknown field: the server persists it and the playlist sits
    // permanently empty with only a server-side log (D5).
    let Some(kind) = kind else {
        if let Some(id) = registry.id_field(&leaf.field, &ctx.caps) {
            if !id_field_takes(id, leaf.operator) {
                out.push(Diagnostic::error(
                    location(),
                    format!(
                        "'{}' can't be compared this way — use \"is\" or \"is not\"",
                        leaf.field
                    ),
                ));
            }
            return;
        }
        let message = if ctx.discovery_failed || ctx.caps.version.is_none() {
            format!(
                "'{}' may not be a field on this server — the playlist will save but may match nothing",
                leaf.field
            )
        } else {
            format!(
                "nokkvi doesn't know '{}' as a field or tag of this server — if the server doesn't either, the playlist stays empty",
                leaf.field
            )
        };
        out.push(Diagnostic::warning(location(), message));
        return;
    };

    // Field exists in nokkvi's registry but was added to Navidrome AFTER
    // this server's version — the server persists the rule and then matches
    // nothing (D5). Only fires when the version is KNOWN and below the floor;
    // an unknown version stays quiet (the unknown-field arm above hedges).
    if let Some((floor, v)) = below_field_floor(kind, &ctx.caps) {
        out.push(Diagnostic::error(
            location(),
            format!(
                "'{}' needs Navidrome {}.{}.{}+ — this server ({}.{}.{}) would save the rule but match nothing",
                leaf.field, floor.0, floor.1, floor.2, v.0, v.1, v.2
            ),
        ));
        return;
    }

    match leaf.operator {
        RuleOperator::InTheRange => {
            if kind.is_multi_valued() && !ctx.caps.tag_ranges {
                // rangeExpr rejects tag/role ranges at REFRESH — saves
                // fine, then permanently-empty (D5).
                out.push(Diagnostic::error(
                    location(),
                    format!(
                        "'{}' is a multi-value field — ranges on it need Navidrome 0.66+",
                        leaf.field
                    ),
                ));
                return;
            }
            // A null end fails the refresh like a missing one.
            let pair_ok = leaf
                .value
                .as_array()
                .is_some_and(|arr| arr.len() == 2 && !arr.iter().any(Value::is_null));
            if !pair_ok {
                out.push(Diagnostic::error(
                    location(),
                    "Range needs exactly a [min, max] pair",
                ));
                return;
            }
            if let Some(message) = operand_diagnostic(leaf, kind, &ctx.caps) {
                out.push(Diagnostic::error(location(), message));
                return;
            }
            let ends = operands(&leaf.value);
            let bare_date = |v: &Value| v.as_str().is_some_and(|s| s.len() == 10);
            if kind.is_timestamp() && ends[0] == ends[1] && bare_date(&ends[0]) {
                out.push(Diagnostic::warning(
                    location(),
                    "Both ends are the same moment, midnight — for one day, end at the next",
                ));
            } else if ends[1].as_str() == Some("") {
                out.push(Diagnostic::warning(
                    location(),
                    "The range has no end, so it matches nothing",
                ));
            }
        }
        RuleOperator::Before | RuleOperator::After | RuleOperator::Gt | RuleOperator::Lt => {
            // Less and greater take one value: a list or null fails the
            // refresh, on every kind of field.
            if leaf.value.is_array() || leaf.value.is_null() {
                out.push(Diagnostic::error(location(), "Needs one value"));
                return;
            }
            if let Some(message) = operand_diagnostic(leaf, kind, &ctx.caps) {
                out.push(Diagnostic::error(location(), message));
            }
        }
        RuleOperator::InTheLast | RuleOperator::NotInTheLast => {
            if kind.is_multi_valued() {
                // periodExpr takes columns only: the refresh fails.
                out.push(Diagnostic::error(
                    location(),
                    format!("'{}' isn't a date — count days on a date field", leaf.field),
                ));
                return;
            }
            // The column is compared with a date's text, which is above every
            // number, and somewhere among the texts.
            let effect = match kind.class() {
                FieldClass::Date => None,
                FieldClass::Number | FieldClass::Bool => Some(match_of_nothing(
                    leaf.operator == RuleOperator::NotInTheLast,
                )),
                FieldClass::Text => Some("counting days on it means nothing"),
            };
            if let Some(effect) = effect {
                out.push(Diagnostic::warning(
                    location(),
                    format!("'{}' isn't a date — {effect}", leaf.field),
                ));
            }
            // The server ParseInts the value at refresh — a non-integer
            // saves fine then hard-fails evaluation (D5).
            let integer_ok = leaf.value.as_i64().is_some()
                || leaf
                    .value
                    .as_str()
                    .is_some_and(|s| s.parse::<i64>().is_ok());
            if !integer_ok {
                out.push(Diagnostic::error(
                    location(),
                    "Needs a whole number of days",
                ));
            }
        }
        RuleOperator::IsMissing | RuleOperator::IsPresent => {
            if !registry.presence_ops_valid(&leaf.field, &ctx.caps) {
                let message = match kind {
                    FieldKind::Role | FieldKind::Tag => {
                        "Presence checks need Navidrome 0.62+".to_owned()
                    }
                    FieldKind::Column(def) if def.nullable => {
                        // Valid on ≥0.63 only — the caps said no.
                        format!(
                            "'{}' supports presence checks only on Navidrome 0.63+ — this server would fail every refresh",
                            leaf.field
                        )
                    }
                    FieldKind::Column(_) => format!(
                        "'{}' doesn't support presence checks — the playlist would save, then every refresh fails and it stays empty",
                        leaf.field
                    ),
                };
                out.push(Diagnostic::error(location(), message));
            } else if !is_bool_coercible(&leaf.value) {
                // The GUI always writes a bool here, but raw-JSON / .nsp
                // import can carry a non-bool operand. The server's
                // `missingExpr` type-asserts `value.(bool)` after failing to
                // coerce it, aborting every refresh (D5).
                out.push(Diagnostic::error(
                    location(),
                    format!("'{}' presence check needs true or false", leaf.field),
                ));
            }
        }
        RuleOperator::Is | RuleOperator::IsNot => {
            // `is null` is a rule of its own: no value there ("never played").
            if leaf.value.is_null() {
                return;
            }
            if let Some(message) = operand_diagnostic(leaf, kind, &ctx.caps) {
                out.push(Diagnostic::error(location(), message));
                return;
            }
            let negated = leaf.operator == RuleOperator::IsNot;
            // The column holds a time of day too, so a bare date is one
            // instant of it.
            if kind.is_timestamp()
                && operands(&leaf.value)
                    .iter()
                    .any(|v| v.as_str().is_some_and(|s| s.len() <= 10))
            {
                let can_be_unset = matches!(kind, FieldKind::Column(def) if def.can_be_unset());
                let effect = match (negated, can_be_unset) {
                    (false, _) => "nothing",
                    (true, false) => "every song",
                    (true, true) => "every song that has a date there",
                };
                out.push(Diagnostic::warning(
                    location(),
                    format!(
                        "'{}' includes the time of day, so this matches almost {effect} — for one day, use a range up to the next",
                        leaf.field
                    ),
                ));
            }
            let library = leaf
                .value
                .as_i64()
                .or_else(|| leaf.value.as_str().and_then(|s| s.trim().parse().ok()));
            if leaf.field.eq_ignore_ascii_case("library_id")
                && let Some(id) = library
                && !ctx.known_library_ids.is_empty()
                && !ctx
                    .known_library_ids
                    .iter()
                    .any(|known| i64::from(*known) == id)
            {
                // A user who is no admin is told of the libraries shared with
                // them only, so "deleted" would be a guess.
                let effect = match_of_nothing(negated);
                out.push(Diagnostic::warning(
                    location(),
                    format!("You have no library with id {id} — {effect}"),
                ));
            }
        }
        RuleOperator::Contains
        | RuleOperator::NotContains
        | RuleOperator::StartsWith
        | RuleOperator::EndsWith => {
            if ctx.caps.timestamps_are_instants && kind.is_timestamp() {
                out.push(Diagnostic::error(
                    location(),
                    format!(
                        "'{}' is a date — use before, after or a range instead of text",
                        leaf.field
                    ),
                ));
            }
        }
        RuleOperator::InPlaylist | RuleOperator::NotInPlaylist => {}
    }
}

// =========================================================================
// Seed presets
// =========================================================================

/// One seeded preset — a named `SmartRules` constructor. Purely seeds:
/// fully editable after insertion, never a ceiling.
pub struct PresetDef {
    pub name: &'static str,
    pub description: &'static str,
    pub build: fn() -> SmartRules,
}

fn leaf(op: RuleOperator, field: &str, value: Value) -> CriteriaNode {
    CriteriaNode::Leaf(RuleLeaf::new(op, field, value))
}

fn preset(
    conjunction: Conjunction,
    nodes: Vec<CriteriaNode>,
    sort: &str,
    descending: bool,
    limit: u64,
) -> SmartRules {
    let mut rules = SmartRules::new_empty();
    let mut root = CriteriaGroup::new(conjunction);
    root.nodes = nodes;
    rules.root = Some(root);
    rules.sort = SortSpec {
        raw: None,
        keys: vec![SortKey {
            field: sort.to_owned(),
            descending,
        }],
    };
    rules.limit = Some(limit);
    rules
}

/// The 5 seeded preset trees, mirroring the owner's proven recipes.
/// Comeback Queue is the tiered any-of-alls — it exercises the
/// flat-plus-one group render.
pub const SEED_PRESETS: &[PresetDef] = &[
    PresetDef {
        name: "Never Played",
        description: "Everything with zero plays, oldest additions first",
        build: || {
            preset(
                Conjunction::All,
                vec![leaf(RuleOperator::Is, "playcount", Value::from(0))],
                "dateadded",
                false,
                500,
            )
        },
    },
    PresetDef {
        name: "Heavy Rotation",
        description: "Your most-played tracks",
        build: || {
            preset(
                Conjunction::All,
                vec![leaf(RuleOperator::Gt, "playcount", Value::from(5))],
                "playcount",
                true,
                200,
            )
        },
    },
    PresetDef {
        name: "Forgotten Loves",
        description: "Loved tracks you haven't played in 90 days",
        build: || {
            preset(
                Conjunction::All,
                vec![
                    leaf(RuleOperator::Is, "loved", Value::Bool(true)),
                    leaf(RuleOperator::NotInTheLast, "lastplayed", Value::from(90)),
                ],
                "dateloved",
                true,
                100,
            )
        },
    },
    PresetDef {
        name: "Comeback Queue",
        description: "High-rated tracks on a per-tier cooldown — higher ratings recur sooner",
        build: || {
            let tier = |rating: i64, days: i64| {
                let mut group = CriteriaGroup::new(Conjunction::All);
                group.nodes = vec![
                    leaf(RuleOperator::Is, "rating", Value::from(rating)),
                    leaf(RuleOperator::NotInTheLast, "lastplayed", Value::from(days)),
                ];
                CriteriaNode::Group(group)
            };
            let loved_tier = {
                let mut group = CriteriaGroup::new(Conjunction::All);
                group.nodes = vec![
                    leaf(RuleOperator::Is, "loved", Value::Bool(true)),
                    leaf(RuleOperator::NotInTheLast, "lastplayed", Value::from(10)),
                ];
                CriteriaNode::Group(group)
            };
            preset(
                Conjunction::Any,
                vec![tier(3, 90), tier(4, 30), tier(5, 15), loved_tier],
                "lastplayed",
                false,
                1000,
            )
        },
    },
    PresetDef {
        name: "Recently Added",
        description: "The newest additions to the library",
        build: || {
            preset(
                Conjunction::All,
                vec![leaf(RuleOperator::InTheLast, "dateadded", Value::from(30))],
                "dateadded",
                true,
                500,
            )
        },
    },
];

// =========================================================================
// .nsp file envelope (import)
// =========================================================================

/// Navidrome's .nsp size cap, mirrored (`parse_nsp.go`: 100 KB LimitReader).
pub const NSP_MAX_BYTES: usize = 100 * 1024;

/// A parsed .nsp file: playlist metadata + the criteria object (the file's
/// top level IS the criteria, with name/comment/public riding alongside —
/// `parse_nsp.go` `nspFile` embeds `criteria.Criteria`).
#[derive(Debug, Clone, PartialEq)]
pub struct NspEnvelope {
    pub name: Option<String>,
    pub comment: Option<String>,
    pub public: Option<bool>,
    /// The criteria value (the source object minus name/comment/public) —
    /// wire-identical to the REST `rules` body.
    pub criteria: Value,
}

/// Parse .nsp bytes the way the server does: 100 KB cap, JSON comments
/// stripped (`jsoncommentstrip`), then the flat envelope. Error strings are
/// user-facing (the import failure toast).
pub fn parse_nsp_envelope(bytes: &[u8]) -> Result<NspEnvelope, String> {
    if bytes.len() > NSP_MAX_BYTES {
        return Err("file exceeds 100 KB".to_owned());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "couldn't parse JSON".to_owned())?;
    let stripped = strip_json_comments(text);
    let value: Value =
        serde_json::from_str(&stripped).map_err(|_| "couldn't parse JSON".to_owned())?;
    let Some(obj) = value.as_object() else {
        return Err("no rules object found".to_owned());
    };
    let has_rules = obj
        .keys()
        .any(|k| matches!(k.to_lowercase().as_str(), "all" | "any"));
    if !has_rules {
        return Err("no rules object found".to_owned());
    }
    let mut criteria = obj.clone();
    let name = criteria
        .remove("name")
        .and_then(|v| v.as_str().map(str::to_string));
    let comment = criteria
        .remove("comment")
        .and_then(|v| v.as_str().map(str::to_string));
    let public = criteria.remove("public").and_then(|v| v.as_bool());
    Ok(NspEnvelope {
        name,
        comment,
        public,
        criteria: Value::Object(criteria),
    })
}

/// Strip `//` line and `/* */` block comments OUTSIDE string literals —
/// the `jsoncommentstrip` behavior the server applies before parsing.
///
/// Operates on RAW BYTES and copies non-comment bytes verbatim: every
/// comment/string marker (`/ * " \` and newline) is ASCII, and multi-byte
/// UTF-8 continuation bytes (0x80–0xBF) never collide with them, so the
/// scan never splits a code point. Copying whole bytes (not `byte as char`)
/// keeps non-ASCII playlist names and comments intact on import.
fn strip_json_comments(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            out.push(b);
            if b == b'\\' && i + 1 < bytes.len() {
                out.push(bytes[i + 1]);
                i += 2;
                continue;
            }
            if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => {
                in_string = true;
                out.push(b);
                i += 1;
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    // `out` is `input` minus whole ASCII comment runs, so it stays valid
    // UTF-8; the fallback keeps the fn total rather than risk a panic.
    String::from_utf8(out).unwrap_or_default()
}

// =========================================================================
// Tag discovery projection
// =========================================================================

/// Distinct tag names + per-name value lists (ordered by song count desc)
/// projected from `GET /api/tag` rows — the registry-merge + autocomplete
/// source.
#[derive(Debug, Clone, Default)]
pub struct TagDiscovery {
    pub tag_names: Vec<String>,
    pub values_by_tag: HashMap<String, Vec<String>>,
}

impl TagDiscovery {
    /// Build from raw `(tag_name, tag_value, song_count)` rows.
    pub fn from_rows<I: IntoIterator<Item = (String, String, u64)>>(rows: I) -> Self {
        let mut values: HashMap<String, Vec<(String, u64)>> = HashMap::new();
        for (name, value, song_count) in rows {
            let name = name.to_lowercase();
            values.entry(name).or_default().push((value, song_count));
        }
        let mut tag_names: Vec<String> = values.keys().cloned().collect();
        tag_names.sort();
        let values_by_tag = values
            .into_iter()
            .map(|(name, mut vals)| {
                vals.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                (name, vals.into_iter().map(|(v, _)| v).collect())
            })
            .collect();
        Self {
            tag_names,
            values_by_tag,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Strip the .nsp envelope's name/comment for the criteria-only value
    /// (they are playlist metadata, not rules — but note the full-envelope
    /// test below shows they'd survive via `extra` anyway).
    fn criteria_of(mut v: Value) -> Value {
        if let Some(obj) = v.as_object_mut() {
            obj.remove("name");
            obj.remove("comment");
        }
        v
    }

    fn roundtrip(v: &Value) -> Value {
        SmartRules::parse(v).to_value()
    }

    // --- Round-trip fixtures from the owner's LIVE corpus -----------------

    /// comeback_queue.nsp — the tiered any-of-alls.
    #[test]
    fn roundtrip_comeback_queue_fixture() {
        let v = criteria_of(json!({
            "name": "Comeback Queue",
            "comment": "smart playlist - High-rated tracks on a per-tier cooldown; higher rating recurs sooner.",
            "any": [
                { "all": [ { "is": { "rating": 3 } }, { "notInTheLast": { "lastplayed": 90 } } ] },
                { "all": [ { "is": { "rating": 4 } }, { "notInTheLast": { "lastplayed": 30 } } ] },
                { "all": [ { "is": { "rating": 5 } }, { "notInTheLast": { "lastplayed": 15 } } ] },
                { "all": [ { "is": { "loved": true } }, { "notInTheLast": { "lastplayed": 10 } } ] }
            ],
            "sort": "lastplayed",
            "order": "asc",
            "limit": 1000
        }));
        assert_eq!(roundtrip(&v), v);

        let rules = SmartRules::parse(&v);
        let root = rules.root.as_ref().expect("root parses");
        assert_eq!(root.conjunction, Conjunction::Any);
        assert_eq!(root.nodes.len(), 4);
        assert!(
            root.nodes
                .iter()
                .all(|n| matches!(n, CriteriaNode::Group(_)))
        );
        assert_eq!(rules.max_depth(), 1, "any-of-alls = flat-plus-one");
        assert_eq!(rules.limit, Some(1000));
        assert_eq!(rules.legacy_order.as_deref(), Some("asc"));
    }

    /// movie_tv_soundtracks.nsp — multi-key sort + isNot + nested any.
    #[test]
    fn roundtrip_movie_tv_soundtracks_fixture() {
        let v = criteria_of(json!({
            "all": [
                { "any": [
                    { "is": { "genre": "Soundtrack" } },
                    { "is": { "genre": "Score" } },
                    { "contains": { "releasetype": "soundtrack" } }
                ] },
                { "isNot": { "genre": "Video Game Music" } },
                { "isNot": { "album": "ODDSAC" } },
                { "isNot": { "album": "Tangerine Reef" } }
            ],
            "sort": "album,discnumber,tracknumber",
            "order": "asc",
            "limit": 1000
        }));
        assert_eq!(roundtrip(&v), v);

        let rules = SmartRules::parse(&v);
        assert_eq!(
            rules.sort.keys,
            vec![
                SortKey {
                    field: "album".into(),
                    descending: false
                },
                SortKey {
                    field: "discnumber".into(),
                    descending: false
                },
                SortKey {
                    field: "tracknumber".into(),
                    descending: false
                },
            ],
            "the multi-key comma string parses into ordered keys"
        );
    }

    /// forgotten_loves.nsp — the order:"desc" legacy form, preserved
    /// UN-folded on a no-edit round-trip.
    #[test]
    fn roundtrip_preserves_order_desc_unfolded() {
        let v = criteria_of(json!({
            "all": [
                { "is": { "loved": true } },
                { "notInTheLast": { "lastplayed": 90 } }
            ],
            "sort": "dateloved",
            "order": "desc",
            "limit": 100
        }));
        assert_eq!(roundtrip(&v), v);

        let rules = SmartRules::parse(&v);
        assert_eq!(rules.legacy_order.as_deref(), Some("desc"));
        assert_eq!(
            rules.sort.keys,
            vec![SortKey {
                field: "dateloved".into(),
                descending: false
            }],
            "the typed keys mirror the raw string WITHOUT the fold"
        );
        assert_eq!(
            rules.effective_sort_keys(),
            vec![SortKey {
                field: "dateloved".into(),
                descending: true
            }],
            "the FORM view applies the order:desc inversion"
        );
    }

    /// A synthetic with refreshDelay + offset + an unknown top-level key +
    /// an unknown operator — everything preserved.
    #[test]
    fn roundtrip_preserves_exotica() {
        let v = json!({
            "all": [
                { "is": { "rating": 5 } },
                { "futureOp": { "novelty": 1 } },
                { "startsWith": { "title": "A" } }
            ],
            "sort": "+rating,-year",
            "limit": 42,
            "limitPercent": 10,
            "offset": 5,
            "refreshDelay": "8h",
            "someFutureKey": { "nested": [1, 2, 3] }
        });
        assert_eq!(roundtrip(&v), v);

        let rules = SmartRules::parse(&v);
        assert_eq!(rules.offset, Some(5));
        assert_eq!(rules.limit_percent, Some(10));
        assert_eq!(rules.refresh_delay.as_deref(), Some("8h"));
        assert!(rules.extra.contains_key("someFutureKey"));
        let root = rules.root.expect("root");
        assert!(
            matches!(&root.nodes[1], CriteriaNode::Unknown(u) if u.get("futureOp").is_some()),
            "unknown operator preserved verbatim as an Unknown node"
        );
        assert_eq!(
            rules.sort.keys,
            vec![
                SortKey {
                    field: "rating".into(),
                    descending: false
                },
                SortKey {
                    field: "year".into(),
                    descending: true
                },
            ],
            "+/- prefixes parse"
        );
    }

    /// Feeding the FULL .nsp envelope (name/comment included) also
    /// round-trips — the unknown keys ride `extra`.
    #[test]
    fn roundtrip_full_nsp_envelope_survives_via_extra() {
        let v = json!({
            "name": "Forgotten Loves",
            "comment": "smart playlist - Loved tracks you haven't played in 90 days.",
            "all": [ { "is": { "loved": true } } ],
            "sort": "dateloved",
            "order": "desc",
            "limit": 100
        });
        assert_eq!(roundtrip(&v), v);
    }

    /// Sort EDIT is the one canonicalization point: raw dropped, legacy
    /// order folded away, canonical `-`-prefixed comma string emitted.
    #[test]
    fn edit_sort_folds_legacy_order_canonically() {
        let v = criteria_of(json!({
            "all": [ { "is": { "loved": true } } ],
            "sort": "dateloved,playcount",
            "order": "desc",
            "limit": 100
        }));
        let mut rules = SmartRules::parse(&v);
        let mut effective = rules.effective_sort_keys();
        assert_eq!(
            effective,
            vec![
                SortKey {
                    field: "dateloved".into(),
                    descending: true
                },
                SortKey {
                    field: "playcount".into(),
                    descending: true
                },
            ]
        );
        // User flips the second key to ascending.
        effective[1].descending = false;
        rules.edit_sort(effective);

        let out = rules.to_value();
        assert_eq!(out["sort"], "-dateloved,playcount");
        assert!(
            out.get("order").is_none(),
            "the legacy order key is folded away on edit"
        );
    }

    // --- Operator enum ----------------------------------------------------

    /// What the smart playlist form calls each condition.
    #[test]
    fn every_condition_says_what_it_does() {
        use RuleOperator as Op;
        let labels = [
            (Op::Is, "is"),
            (Op::IsNot, "is not"),
            (Op::Contains, "contains"),
            (Op::NotContains, "doesn't contain"),
            (Op::StartsWith, "starts with"),
            (Op::EndsWith, "ends with"),
            (Op::Gt, "is greater than"),
            (Op::Lt, "is less than"),
            (Op::InTheRange, "is in the range"),
            (Op::Before, "is before"),
            (Op::After, "is after"),
            (Op::InTheLast, "in the last (days)"),
            (Op::NotInTheLast, "not in the last (days)"),
            (Op::InPlaylist, "is in playlist"),
            (Op::NotInPlaylist, "is not in playlist"),
            (Op::IsMissing, "is missing"),
            (Op::IsPresent, "is present"),
        ];
        assert_eq!(RuleOperator::ALL.map(|op| (op, op.label())), labels);
    }

    /// The server reads an operator by its exact name (a rule under another is
    /// refused), so the 17 names are held against the frozen list. The
    /// case-insensitive parse matches the server's ToLower; unknown keys yield
    /// None.
    #[test]
    fn rule_operators_keep_their_wire_names() {
        assert_eq!(RuleOperator::ALL.len(), 17);
        crate::types::saved_names::assert_frozen(
            "rule_operators",
            RuleOperator::ALL,
            |op| op.wire_key().to_owned(),
            RuleOperator::from_wire_key,
        );
        for op in RuleOperator::ALL {
            assert_eq!(
                RuleOperator::from_wire_key(&op.wire_key().to_uppercase()),
                Some(op)
            );
        }
        assert_eq!(RuleOperator::from_wire_key("notInTheRange"), None);
        assert_eq!(RuleOperator::from_wire_key("regex"), None);
    }

    // --- Validation matrix ------------------------------------------------

    fn ctx_with<'a>(caps: ServerCaps) -> ValidationContext<'a> {
        ValidationContext {
            caps,
            playlists: &[],
            playlists_loaded: false,
            session_target_id: None,
            known_library_ids: &[],
            discovery_failed: false,
            name: "Valid Name",
        }
    }

    fn caps_063() -> ServerCaps {
        ServerCaps::from_version_str("0.63.2")
    }

    fn caps_062() -> ServerCaps {
        ServerCaps::from_version_str("0.62.0")
    }

    fn errors(d: &[Diagnostic]) -> Vec<&str> {
        d.iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.message.as_str())
            .collect()
    }

    fn warnings(d: &[Diagnostic]) -> Vec<&str> {
        d.iter()
            .filter(|d| d.severity == Severity::Warning)
            .map(|d| d.message.as_str())
            .collect()
    }

    #[test]
    fn validation_empty_root_errors() {
        let registry = FieldRegistry::with_default_tags();
        let rules = SmartRules::new_empty();
        let diags = validate(&rules, &registry, &ctx_with(caps_063()));
        assert!(
            errors(&diags).iter().any(|m| m.contains("No rules")),
            "the blank-create gate: an empty root blocks Preview AND Save"
        );
    }

    #[test]
    fn validation_both_conjunctions_errors() {
        let registry = FieldRegistry::with_default_tags();
        let v = json!({
            "all": [ { "is": { "loved": true } } ],
            "any": [ { "is": { "rating": 5 } } ]
        });
        let rules = SmartRules::parse(&v);
        let diags = validate(&rules, &registry, &ctx_with(caps_063()));
        assert!(errors(&diags).iter().any(|m| m.contains("both")));
        // And it still round-trips (the second conjunction rides extra).
        assert_eq!(rules.to_value(), v);
    }

    /// Fields added after 0.61 carry a version floor — offering them to an
    /// older server would save the rule then permanently-empty the playlist.
    #[test]
    fn field_version_floor_blocks_newer_field() {
        let registry = FieldRegistry::with_default_tags();

        // `missing` arrived in 0.62.0 → error on 0.61, clean on 0.62.
        let rules = SmartRules::parse(&json!({ "all": [ { "is": { "missing": true } } ] }));
        let diags = validate(
            &rules,
            &registry,
            &ctx_with(ServerCaps::from_version_str("0.61.0")),
        );
        assert!(
            errors(&diags)
                .iter()
                .any(|m| m.contains("needs Navidrome 0.62")),
            "a 0.62 field is blocked on 0.61"
        );
        assert!(
            errors(&validate(&rules, &registry, &ctx_with(caps_062()))).is_empty(),
            "the field exists on 0.62"
        );

        // `replaygain_album_gain` alias arrived in 0.63.0 → error on 0.62.
        let rules =
            SmartRules::parse(&json!({ "all": [ { "gt": { "replaygain_album_gain": -5 } } ] }));
        assert!(
            errors(&validate(&rules, &registry, &ctx_with(caps_062())))
                .iter()
                .any(|m| m.contains("needs Navidrome 0.63")),
            "a 0.63 alias is blocked on 0.62"
        );
    }

    /// `albumtype`/`recordingdate` resolve to their server-canonical field so
    /// classification (tag vs scalar column) matches the server.
    #[test]
    fn alias_fields_classified_like_the_server() {
        let registry = FieldRegistry::with_default_tags();

        // albumtype = releasetype TAG (multi-valued): presence OK since 0.62.
        assert!(matches!(registry.lookup("albumtype"), Some(FieldKind::Tag)));
        assert!(
            registry.presence_ops_valid("albumtype", &caps_062())
                && !registry
                    .presence_ops_valid("albumtype", &ServerCaps::from_version_str("0.61.2")),
            "tag presence works since the operators exist"
        );

        // recordingdate = scalar date COLUMN: presence rejected, range OK.
        assert!(
            matches!(registry.lookup("recordingdate"), Some(FieldKind::Column(d)) if d.name == "date"),
            "recordingdate resolves to the date column"
        );
        assert!(
            !registry.presence_ops_valid("recordingdate", &caps_063()),
            "presence on the scalar date column is rejected (matches the server)"
        );
        // A range on recordingdate must NOT be flagged multi-value (the false
        // Save block this fix removes).
        let rules = SmartRules::parse(
            &json!({ "all": [ { "inTheRange": { "recordingdate": ["2000-01-01", "2010-12-31"] } } ] }),
        );
        assert!(
            !errors(&validate(&rules, &registry, &ctx_with(caps_063())))
                .iter()
                .any(|m| m.contains("multi-value")),
            "a date range is valid — not a multi-value field"
        );
    }

    /// The server type-asserts `value.(bool)` on presence ops — a non-bool
    /// operand (reachable via raw JSON / .nsp import) must be blocked.
    #[test]
    fn presence_operand_must_be_bool() {
        let registry = FieldRegistry::with_default_tags();

        let bad = SmartRules::parse(&json!({ "all": [ { "isMissing": { "genre": 2 } } ] }));
        assert!(
            errors(&validate(&bad, &registry, &ctx_with(caps_063())))
                .iter()
                .any(|m| m.contains("true or false")),
            "a non-bool presence operand errors"
        );

        let ok = SmartRules::parse(&json!({ "all": [ { "isMissing": { "genre": true } } ] }));
        assert!(
            errors(&validate(&ok, &registry, &ctx_with(caps_063()))).is_empty(),
            "a real bool operand is fine"
        );

        // strconv.ParseBool-able strings coerce server-side → clean.
        let coerce = SmartRules::parse(&json!({ "all": [ { "isPresent": { "genre": "true" } } ] }));
        assert!(
            errors(&validate(&coerce, &registry, &ctx_with(caps_063()))).is_empty(),
            "a ParseBool-able string coerces"
        );
    }

    #[test]
    fn validation_unknown_field_warns_hedged_on_unknown_server() {
        let registry = FieldRegistry::with_default_tags();
        let v = json!({ "all": [ { "is": { "grooviness": 11 } } ] });
        let rules = SmartRules::parse(&v);

        let diags = validate(&rules, &registry, &ctx_with(caps_063()));
        assert!(
            warnings(&diags)
                .iter()
                .any(|m| m.contains("doesn't know 'grooviness'")),
            "unknown field warns (saves fine, matches nothing — D5)"
        );
        assert!(errors(&diags).is_empty(), "warn-only, never blocks");

        let diags = validate(&rules, &registry, &ctx_with(ServerCaps::default()));
        assert!(
            warnings(&diags).iter().any(|m| m.contains("may not be")),
            "hedged copy when the server version is unknown"
        );
    }

    #[test]
    fn validation_date_literals() {
        let registry = FieldRegistry::with_default_tags();
        let ctx = ctx_with(caps_063());
        for (value, ok) in [
            ("2024-03-01", true),
            ("2024-02-29", true),  // leap year
            ("2023-02-29", false), // not a leap year
            ("2024-13-45", false),
            ("last tuesday", false),
            ("2024-3-1", false),
        ] {
            let v = json!({ "all": [ { "before": { "lastplayed": value } } ] });
            let rules = SmartRules::parse(&v);
            let diags = validate(&rules, &registry, &ctx);
            assert_eq!(
                errors(&diags).is_empty(),
                ok,
                "date literal {value:?} should be ok={ok}"
            );
        }
    }

    /// What `validate` says of one rule on `version`: the messages of its
    /// errors, and of its warnings.
    fn verdict(version: &str, rule: Value) -> (Vec<String>, Vec<String>) {
        let registry = FieldRegistry::with_default_tags();
        let diags = validate(
            &SmartRules::parse(&json!({ "all": [rule] })),
            &registry,
            &ValidationContext {
                known_library_ids: &[1, 9],
                ..ctx_with(ServerCaps::from_version_str(version))
            },
        );
        let of = |severity| {
            diags
                .iter()
                .filter(|d| d.severity == severity)
                .map(|d| d.message.clone())
                .collect()
        };
        (of(Severity::Error), of(Severity::Warning))
    }

    /// Checked against a 0.66.0 server: a rule it answers has no word said
    /// about it, and one it fails on, or answers with nothing (or all),
    /// does.
    #[test]
    fn a_rule_is_judged_as_the_server_judges_it() {
        const FINE: (&str, &str) = ("", "");
        for (version, rule, (error, warning)) in [
            // Dates: a year or a month will do, a time of day since 0.66.
            (
                "0.66.0",
                json!({ "after": { "releasedate": "1994" } }),
                FINE,
            ),
            (
                "0.63.2",
                json!({ "is": { "releasedate": "1994-05" } }),
                FINE,
            ),
            (
                "0.63.2",
                json!({ "after": { "lastplayed": "2024-05" } }),
                FINE,
            ),
            (
                "0.66.0",
                json!({ "gt": { "lastplayed": "2024-05-01T10:30:00+02:00" } }),
                FINE,
            ),
            (
                "0.66.0",
                json!({ "gt": { "lastplayed": "2024-05-01 10:30:00.5" } }),
                FINE,
            ),
            (
                "0.65.0",
                json!({ "gt": { "lastplayed": "2024-05-01 10:30:00" } }),
                FINE,
            ),
            // A bare year on a timestamp, before and after 0.66.
            ("0.66.0", json!({ "after": { "dateadded": "2020" } }), FINE),
            (
                "0.65.0",
                json!({ "after": { "dateadded": "2020" } }),
                ("a whole date", ""),
            ),
            // The text dates are "" on a song without one.
            ("0.66.0", json!({ "is": { "date": "" } }), FINE),
            ("0.66.0", json!({ "gt": { "releasedate": 1990 } }), FINE),
            ("0.66.0", json!({ "is": { "playcount": false } }), FINE),
            // What only fails as a rule on ids, on tags before 0.62, or does
            // not mean what it says.
            (
                "0.66.0",
                json!({ "contains": { "artist_id": "x" } }),
                ("can't be compared", ""),
            ),
            (
                "0.66.0",
                json!({ "isMissing": { "album_id": true } }),
                ("can't be compared", ""),
            ),
            ("0.66.0", json!({ "isMissing": { "mood_id": true } }), FINE),
            (
                "0.66.0",
                json!({ "is": { "albumtype_id": "x" } }),
                ("", "'albumtype_id'"),
            ),
            (
                "0.61.2",
                json!({ "isMissing": { "genre": true } }),
                ("0.62+", ""),
            ),
            (
                "0.66.0",
                json!({ "inTheLast": { "title": 30 } }),
                ("", "means nothing"),
            ),
            (
                "0.66.0",
                json!({ "isNot": { "lastplayed": "2024-01-01" } }),
                ("", "almost every song that has a date there"),
            ),
            (
                "0.66.0",
                json!({ "inTheRange": { "dateadded": ["2024-01-05", "2024-01-05"] } }),
                ("", "end at the next"),
            ),
            (
                "0.66.0",
                json!({ "inTheRange": { "genre": ["A", ""] } }),
                ("", "has no end"),
            ),
            (
                "0.66.0",
                json!({ "gt": { "releasedate": "2024-05-01T10:30:00Z" } }),
                ("Dates must be", ""),
            ),
            (
                "0.66.0",
                json!({ "gt": { "lastplayed": "2024-05-01T25:00:00" } }),
                ("Dates must be", ""),
            ),
            (
                "0.66.0",
                json!({ "gt": { "lastplayed": "" } }),
                ("Pick a date", ""),
            ),
            (
                "0.66.0",
                json!({ "is": { "dateadded": "" } }),
                ("Pick a date", ""),
            ),
            (
                "0.66.0",
                json!({ "inTheRange": { "dateadded": ["2024-01-01", ""] } }),
                ("Pick a date", ""),
            ),
            // No value at all is a rule of its own.
            ("0.66.0", json!({ "is": { "lastplayed": null } }), FINE),
            (
                "0.66.0",
                json!({ "lt": { "lastplayed": null } }),
                ("one value", ""),
            ),
            (
                "0.66.0",
                json!({ "lt": { "year": [1990, 1999] } }),
                ("one value", ""),
            ),
            // A bare date is one instant of a timestamp.
            (
                "0.66.0",
                json!({ "is": { "dateadded": "2026-12-01" } }),
                ("", "matches almost nothing"),
            ),
            (
                "0.66.0",
                json!({ "isNot": { "dateadded": "2026-12-01" } }),
                ("", "matches almost every song"),
            ),
            (
                "0.66.0",
                json!({ "is": { "releasedate": "1994-05-10" } }),
                FINE,
            ),
            // Text on a timestamp fails since 0.66.
            (
                "0.66.0",
                json!({ "contains": { "dateadded": "2026-12" } }),
                ("is a date", ""),
            ),
            (
                "0.65.0",
                json!({ "contains": { "dateadded": "2026-12" } }),
                FINE,
            ),
            (
                "0.66.0",
                json!({ "startsWith": { "releasedate": "199" } }),
                FINE,
            ),
            // Counting days takes a date field and a bare number.
            (
                "0.66.0",
                json!({ "inTheLast": { "genre": 30 } }),
                ("isn't a date", ""),
            ),
            (
                "0.66.0",
                json!({ "inTheLast": { "rating": 30 } }),
                ("", "matches nothing"),
            ),
            (
                "0.66.0",
                json!({ "notInTheLast": { "rating": 30 } }),
                ("", "matches every song"),
            ),
            (
                "0.66.0",
                json!({ "inTheLast": { "lastplayed": "30" } }),
                FINE,
            ),
            (
                "0.66.0",
                json!({ "inTheLast": { "lastplayed": " 30" } }),
                ("days", ""),
            ),
            // Before and after are less and greater, on a number too.
            ("0.66.0", json!({ "before": { "year": 1990 } }), FINE),
            (
                "0.66.0",
                json!({ "before": { "year": "1990-01-01" } }),
                ("a number", ""),
            ),
            (
                "0.66.0",
                json!({ "is": { "rating": "" } }),
                ("a number", ""),
            ),
            ("0.66.0", json!({ "is": { "rating": "4" } }), FINE),
            ("0.66.0", json!({ "is": { "rating": [4, 5] } }), FINE),
            // Ranges.
            (
                "0.66.0",
                json!({ "inTheRange": { "genre": ["A", "M"] } }),
                FINE,
            ),
            (
                "0.65.0",
                json!({ "inTheRange": { "genre": ["A", "M"] } }),
                ("need Navidrome 0.66+", ""),
            ),
            (
                "0.66.0",
                json!({ "inTheRange": { "year": [1990, null] } }),
                ("[min, max] pair", ""),
            ),
            // Playlists.
            (
                "0.66.0",
                json!({ "inPlaylist": { "id": "" } }),
                ("Pick a playlist", ""),
            ),
            (
                "0.64.1",
                json!({ "inPlaylist": { "path": "mix.nsp" } }),
                FINE,
            ),
            (
                "0.64.0",
                json!({ "inPlaylist": { "path": "mix.nsp" } }),
                ("playlist", ""),
            ),
            // Libraries, however the id is written.
            ("0.66.0", json!({ "isNot": { "library_id": 9 } }), FINE),
            (
                "0.66.0",
                json!({ "is": { "library_id": 99 } }),
                ("", "no library with id 99 — matches nothing"),
            ),
            (
                "0.66.0",
                json!({ "isNot": { "Library_ID": "99" } }),
                ("", "no library with id 99 — matches every song"),
            ),
            // The id fields 0.66 added.
            ("0.66.0", json!({ "is": { "album_id": "a1" } }), FINE),
            ("0.66.0", json!({ "is": { "composer_id": "a1" } }), FINE),
            (
                "0.65.0",
                json!({ "is": { "album_id": "a1" } }),
                ("", "'album_id'"),
            ),
            (
                "0.66.0",
                json!({ "is": { "nonsense_id": "a1" } }),
                ("", "'nonsense_id'"),
            ),
        ] {
            let (errors, warnings) = verdict(version, rule.clone());
            for (said, expected) in [(&errors, error), (&warnings, warning)] {
                let right = match expected {
                    "" => said.is_empty(),
                    part => said.len() == 1 && said[0].contains(part),
                };
                assert!(
                    right,
                    "{rule} on {version}: errors {errors:?}, warnings {warnings:?}"
                );
            }
        }
    }

    /// The operator picker leaves out what [`validate`] would object to
    /// whatever the value, and nothing else.
    #[test]
    fn the_operator_picker_offers_what_the_server_takes() {
        let registry = FieldRegistry::with_default_tags();
        for (version, field, op, offered) in [
            ("0.66.0", "genre", RuleOperator::InTheRange, true),
            ("0.65.0", "genre", RuleOperator::InTheRange, false),
            ("0.65.0", "year", RuleOperator::InTheRange, true),
            ("0.66.0", "rating", RuleOperator::InTheLast, false),
            ("0.66.0", "genre", RuleOperator::NotInTheLast, false),
            ("0.66.0", "lastplayed", RuleOperator::InTheLast, true),
            ("0.66.0", "dateadded", RuleOperator::Contains, false),
            ("0.65.0", "dateadded", RuleOperator::Contains, true),
            ("0.66.0", "releasedate", RuleOperator::Contains, true),
            ("0.66.0", "year", RuleOperator::Before, true),
            ("0.66.0", "composer_id", RuleOperator::Contains, false),
            ("0.66.0", "composer_id", RuleOperator::IsNot, true),
            ("0.66.0", "whoknows", RuleOperator::InTheLast, true),
        ] {
            let caps = ServerCaps::from_version_str(version);
            assert_eq!(
                registry.offers_operator(field, op, &caps),
                offered,
                "{op:?} on {field}, {version}"
            );
        }
    }

    #[test]
    fn validation_presence_ops_version_matrix() {
        let registry = FieldRegistry::with_default_tags();
        // Non-nullable column: rejected on EVERY version (missingExpr's
        // default arm — hard-fails refresh, permanently-empty playlist).
        for caps in [caps_062(), caps_063()] {
            let v = json!({ "all": [ { "isMissing": { "title": true } } ] });
            let diags = validate(&SmartRules::parse(&v), &registry, &ctx_with(caps));
            assert!(
                !errors(&diags).is_empty(),
                "isMissing on a non-nullable column must error on every caps"
            );
        }
        // Nullable column: ok on ≥0.63, error on ≤0.62.
        let v = json!({ "all": [ { "isMissing": { "lyrics": true } } ] });
        let d62 = validate(&SmartRules::parse(&v), &registry, &ctx_with(caps_062()));
        assert!(
            errors(&d62).iter().any(|m| m.contains("0.63+")),
            "nullable column presence op errors on 0.62 with version copy"
        );
        let d63 = validate(&SmartRules::parse(&v), &registry, &ctx_with(caps_063()));
        assert!(errors(&d63).is_empty(), "…and passes on 0.63");
        // Tags/roles: everywhere.
        for field in ["genre", "composer"] {
            let v = json!({ "all": [ { "isMissing": { field: true } } ] });
            for caps in [caps_062(), caps_063()] {
                let diags = validate(&SmartRules::parse(&v), &registry, &ctx_with(caps));
                assert!(
                    errors(&diags).is_empty(),
                    "tag/role presence op must pass everywhere ({field})"
                );
            }
        }
    }

    #[test]
    fn validation_range_on_tag_errors() {
        let registry = FieldRegistry::with_default_tags();
        let v = json!({ "all": [ { "inTheRange": { "genre": ["A", "Z"] } } ] });
        let diags = validate(&SmartRules::parse(&v), &registry, &ctx_with(caps_063()));
        assert!(
            errors(&diags).iter().any(|m| m.contains("multi-value")),
            "rangeExpr rejects tag/role ranges at refresh — must error"
        );
    }

    #[test]
    fn validation_days_must_be_integer() {
        let registry = FieldRegistry::with_default_tags();
        let v = json!({ "all": [ { "inTheLast": { "lastplayed": "ninety" } } ] });
        let diags = validate(&SmartRules::parse(&v), &registry, &ctx_with(caps_063()));
        assert!(errors(&diags).iter().any(|m| m.contains("days")));
    }

    #[test]
    fn validation_dangling_ref_suppressed_until_list_loads() {
        let registry = FieldRegistry::with_default_tags();
        let v = json!({ "all": [ { "inPlaylist": { "id": "gone-1" } } ] });
        let rules = SmartRules::parse(&v);

        // Unloaded list: SUPPRESSED (never false-fire against emptiness).
        let ctx = ctx_with(caps_063());
        let diags = validate(&rules, &registry, &ctx);
        assert!(
            warnings(&diags).is_empty(),
            "dangling-ref must stay silent while playlists_loaded is false"
        );

        // Loaded list without the id: fires.
        let playlists = vec![("p1".to_owned(), "Road Trip".to_owned())];
        let ctx = ValidationContext {
            playlists: &playlists,
            playlists_loaded: true,
            ..ctx_with(caps_063())
        };
        let diags = validate(&rules, &registry, &ctx);
        assert!(
            warnings(&diags)
                .iter()
                .any(|m| m.contains("no longer exists")),
            "dangling ref warns once the list is genuinely loaded"
        );

        // The other way round it takes every song in.
        for (op, effect) in [
            ("inPlaylist", "matches nothing"),
            ("notInPlaylist", "matches every song"),
        ] {
            let v = json!({ "all": [ { op: { "id": "gone-1" } } ] });
            let diags = validate(&SmartRules::parse(&v), &registry, &ctx);
            assert!(
                warnings(&diags).iter().any(|m| m.ends_with(effect)),
                "{op}: {diags:?}"
            );
        }
    }

    #[test]
    fn validation_self_reference_errors() {
        let registry = FieldRegistry::with_default_tags();
        let v = json!({ "all": [ { "inPlaylist": { "id": "me" } } ] });
        let rules = SmartRules::parse(&v);
        let ctx = ValidationContext {
            session_target_id: Some("me"),
            ..ctx_with(caps_063())
        };
        let diags = validate(&rules, &registry, &ctx);
        assert!(
            errors(&diags).iter().any(|m| m.contains("itself")),
            "a self-reference is an error"
        );
    }

    #[test]
    fn validation_sort_and_limit_lanes() {
        let registry = FieldRegistry::with_default_tags();
        let v = json!({
            "all": [ { "is": { "loved": true } } ],
            "sort": "random,notafield",
            "offset": 10
        });
        let rules = SmartRules::parse(&v);
        let diags = validate(&rules, &registry, &ctx_with(caps_063()));
        let warns = warnings(&diags);
        assert!(
            !warns.iter().any(|m| m.contains("andom")),
            "random is a sort like any other: {warns:?}"
        );
        assert!(warns.iter().any(|m| m.contains("skips it")));
        assert!(warns.iter().any(|m| m.contains("Offset")));

        let v = json!({ "all": [ { "is": { "loved": true } } ], "limitPercent": 250 });
        let diags = validate(&SmartRules::parse(&v), &registry, &ctx_with(caps_063()));
        assert!(errors(&diags).iter().any(|m| m.contains("1 and 100")));
    }

    #[test]
    fn validation_name_lanes() {
        let registry = FieldRegistry::with_default_tags();
        let v = json!({ "all": [ { "is": { "loved": true } } ] });
        let rules = SmartRules::parse(&v);

        let ctx = ValidationContext {
            name: "  ",
            ..ctx_with(caps_063())
        };
        let diags = validate(&rules, &registry, &ctx);
        assert!(errors(&diags).iter().any(|m| m.contains("empty")));

        // Duplicate name warns (loaded list), excluding the session target.
        let playlists = vec![
            ("p1".to_owned(), "Road Trip".to_owned()),
            ("me".to_owned(), "My Own".to_owned()),
        ];
        let ctx = ValidationContext {
            name: "road trip",
            playlists: &playlists,
            playlists_loaded: true,
            session_target_id: Some("me"),
            ..ctx_with(caps_063())
        };
        let diags = validate(&rules, &registry, &ctx);
        assert!(
            warnings(&diags)
                .iter()
                .any(|m| m.contains("already exists"))
        );

        // The session target's own name never self-warns.
        let ctx = ValidationContext {
            name: "My Own",
            playlists: &playlists,
            playlists_loaded: true,
            session_target_id: Some("me"),
            ..ctx_with(caps_063())
        };
        let diags = validate(&rules, &registry, &ctx);
        assert!(warnings(&diags).is_empty());
    }

    // --- ServerCaps -------------------------------------------------------

    #[test]
    fn server_caps_version_matrix() {
        let c = ServerCaps::from_version_str("0.62.0");
        assert_eq!(c.version, Some((0, 62, 0)));
        assert!(c.rules_via_rest);
        assert!(c.rules_put_preserves_unsent);
        assert!(c.sync_via_put);
        assert!(!c.nullable_column_presence_ops);
        assert!(!c.put_nils_evaluated_at);

        let c = ServerCaps::from_version_str("0.63.2 (49c5cc98)");
        assert_eq!(c.version, Some((0, 63, 2)));
        assert!(c.nullable_column_presence_ops);
        // The PUT-path EvaluatedAt nil and per-playlist refreshDelay both
        // shipped in v0.64.0 — false for every 0.63.x.
        assert!(!c.put_nils_evaluated_at);
        assert!(!c.per_playlist_refresh_delay);

        let c = ServerCaps::from_version_str("0.60.3");
        assert!(!c.rules_via_rest);

        let c = ServerCaps::from_version_str("garbage");
        assert_eq!(c.version, None);
        assert!(
            !c.rules_via_rest,
            "unparseable ⇒ all-false (feature-hidden)"
        );
    }

    /// Both 0.64-floored capabilities shipped in v0.64.0.
    #[test]
    fn server_caps_064_enables_refresh_delay_and_evaluated_at_nil() {
        let c = ServerCaps::from_version_str("0.64.0");
        assert_eq!(c.version, Some((0, 64, 0)));
        assert!(c.put_nils_evaluated_at);
        assert!(c.per_playlist_refresh_delay);
    }

    /// Playlist stars and ratings shipped in v0.64.0: off for every older
    /// server and for a version that doesn't parse.
    #[test]
    fn server_caps_gate_playlist_annotations_at_064() {
        assert!(ServerCaps::from_version_str("0.64.0").playlist_annotations);
        assert!(ServerCaps::from_version_str("0.64.2 (10114574)").playlist_annotations);
        assert!(!ServerCaps::from_version_str("0.63.2").playlist_annotations);
        assert!(!ServerCaps::from_version_str("garbage").playlist_annotations);
        assert!(!ServerCaps::default().playlist_annotations);
    }

    fn caps_064() -> ServerCaps {
        ServerCaps::from_version_str("0.64.0")
    }

    /// The five album-level fields #5899 added in 0.64: plain non-nullable
    /// columns (two dates, three numbers), floored at 0.64.0.
    #[test]
    fn album_level_064_fields_resolve_with_floor() {
        let registry = FieldRegistry::with_default_tags();
        for (name, class) in [
            ("albumdateadded", FieldClass::Date),
            ("albumdatemodified", FieldClass::Date),
            ("albumduration", FieldClass::Number),
            ("albumsongcount", FieldClass::Number),
            ("albumsize", FieldClass::Number),
        ] {
            let Some(FieldKind::Column(def)) = registry.lookup(name) else {
                panic!("{name} must resolve to a static column");
            };
            assert_eq!(def.class, class, "{name} class");
            assert!(!def.nullable, "{name} is not nullable");
            assert_eq!(def.min_server, Some((0, 64, 0)), "{name} floor");
        }
    }

    /// A rule leaf on a 0.64 album field is the existing floor Error on
    /// 0.63.2 and clean on 0.64.0.
    #[test]
    fn album_level_064_leaf_errors_below_floor() {
        let registry = FieldRegistry::with_default_tags();
        let rules = SmartRules::parse(&json!({ "all": [ { "gt": { "albumsongcount": 10 } } ] }));
        let diags = validate(&rules, &registry, &ctx_with(caps_063()));
        assert!(
            errors(&diags)
                .iter()
                .any(|m| m.contains("albumsongcount") && m.contains("0.64.0+")),
            "floor error on 0.63.2: {diags:?}"
        );
        let diags = validate(&rules, &registry, &ctx_with(caps_064()));
        assert!(errors(&diags).is_empty(), "clean on 0.64.0: {diags:?}");
    }

    fn sort_floor_warning_at(diags: &[Diagnostic], i: usize) -> bool {
        diags.iter().any(|d| {
            d.severity == Severity::Warning
                && d.location == DiagnosticLocation::Sort(i)
                && d.message.contains("to sort by")
        })
    }

    /// A sort key on a field newer than a KNOWN server version warns (the
    /// server falls back to title); a new-enough or unknown version stays
    /// quiet.
    #[test]
    fn sort_key_below_field_floor_warns() {
        let registry = FieldRegistry::with_default_tags();
        let rules = SmartRules::parse(&json!({
            "all": [ { "is": { "loved": true } } ],
            "sort": "-albumdateadded,tracknumber"
        }));
        let diags = validate(&rules, &registry, &ctx_with(caps_063()));
        assert!(sort_floor_warning_at(&diags, 0), "0.63.2 warns: {diags:?}");
        assert!(
            !sort_floor_warning_at(&diags, 1),
            "tracknumber has no floor"
        );
        assert!(errors(&diags).is_empty(), "a sort floor never blocks");

        let diags = validate(&rules, &registry, &ctx_with(caps_064()));
        assert!(!sort_floor_warning_at(&diags, 0), "0.64.0 is quiet");

        let diags = validate(&rules, &registry, &ctx_with(ServerCaps::default()));
        assert!(
            !sort_floor_warning_at(&diags, 0),
            "unknown version is quiet"
        );

        // The same gap predates 0.64: `codec` arrived in 0.62.0.
        let rules = SmartRules::parse(&json!({
            "all": [ { "is": { "loved": true } } ],
            "sort": "codec"
        }));
        let diags = validate(
            &rules,
            &registry,
            &ctx_with(ServerCaps::from_version_str("0.61.0")),
        );
        assert!(
            sort_floor_warning_at(&diags, 0),
            "codec on 0.61 warns: {diags:?}"
        );
        let diags = validate(&rules, &registry, &ctx_with(caps_062()));
        assert!(!sort_floor_warning_at(&diags, 0), "codec on 0.62 is quiet");
    }

    // --- Refresh delay -----------------------------------------------------

    /// Everything the server itself re-emits, plus the owner's examples.
    #[test]
    fn refresh_delay_accepts_the_safe_grammar() {
        for ok in [
            "0",
            "1d",
            "1w",
            "90m",
            "12h",
            "1w2d",
            "1.5d",
            "1h30m",
            "1h30m0s",
            "500ms",
            "1.5s",
            "10\u{b5}s",
            "10\u{3bc}s",
            "10us",
            "10ns",
            "36h",
        ] {
            assert!(is_valid_refresh_delay(ok), "{ok:?} must be accepted");
        }
    }

    #[test]
    fn refresh_delay_rejects_outside_the_safe_grammar() {
        let long_digits = format!("{}h", "9".repeat(400));
        for bad in [
            "",
            " ",
            "3 days",
            "1x",
            "-1d",
            "+1d",
            "d",
            "1",
            "00",
            "1.",
            ".5h",
            "1..5h",
            "1D",
            "1d ",
            " 1d",
            "\u{663}d",
            "999999999999w",
            "1mss",
            "1hm",
            long_digits.as_str(),
        ] {
            assert!(!is_valid_refresh_delay(bad), "{bad:?} must be rejected");
        }
    }

    fn refresh_diags(delay: Option<&str>, caps: ServerCaps) -> Vec<Diagnostic> {
        let registry = FieldRegistry::with_default_tags();
        let mut rules = SmartRules::parse(&json!({ "all": [ { "is": { "loved": true } } ] }));
        rules.refresh_delay = delay.map(str::to_owned);
        validate(&rules, &registry, &ctx_with(caps))
            .into_iter()
            .filter(|d| d.location == DiagnosticLocation::RefreshDelay)
            .collect()
    }

    /// An invalid delay fails the whole rules decode on 0.64 (and on an
    /// unknown version, which may be 0.64): an Error. A known pre-0.64 server
    /// re-marshals the rules without the key, so there it only warns.
    #[test]
    fn refresh_delay_invalid_errors_unless_the_server_drops_it() {
        for caps in [caps_064(), ServerCaps::default()] {
            let diags = refresh_diags(Some("3 days"), caps);
            assert_eq!(diags.len(), 1, "{caps:?}: {diags:?}");
            assert_eq!(diags[0].severity, Severity::Error);
            assert_eq!(diags[0].message, "Use a duration like 90m, 12h, 1d or 1w");
        }
        let diags = refresh_diags(Some("3 days"), caps_063());
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].severity, Severity::Warning);
    }

    fn raw_refresh_diags(raw: Value, caps: ServerCaps) -> Vec<Diagnostic> {
        let registry = FieldRegistry::with_default_tags();
        let rules = SmartRules::parse(&json!({
            "all": [ { "is": { "loved": true } } ],
            "refreshDelay": raw
        }));
        validate(&rules, &registry, &ctx_with(caps))
            .into_iter()
            .filter(|d| d.location == DiagnosticLocation::RefreshDelay)
            .collect()
    }

    /// A non-string delay rides `extra`; 0.64 rejects the whole decode on
    /// it, so it is validated like an invalid string. JSON `null` leaves
    /// Go's string empty (unset) and stays quiet.
    #[test]
    fn refresh_delay_non_string_is_validated() {
        for caps in [caps_064(), ServerCaps::default()] {
            let diags = raw_refresh_diags(json!(5), caps);
            assert_eq!(diags.len(), 1, "{caps:?}: {diags:?}");
            assert_eq!(diags[0].severity, Severity::Error);
        }
        let diags = raw_refresh_diags(json!(5), caps_063());
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].severity, Severity::Warning);
        assert!(raw_refresh_diags(Value::Null, caps_064()).is_empty());
    }

    /// Setting the delay replaces every spelling of the key, so a raw
    /// `null`/number riding `extra` can't override the typed value.
    #[test]
    fn set_refresh_delay_replaces_any_raw_spelling() {
        let mut rules = SmartRules::parse(&json!({
            "all": [ { "is": { "loved": true } } ],
            "RefreshDelay": null
        }));
        assert!(rules.carries_refresh_delay(), "a raw key still counts");
        rules.set_refresh_delay(Some("1d".to_owned()));
        assert_eq!(
            rules.to_value(),
            json!({ "all": [ { "is": { "loved": true } } ], "refreshDelay": "1d" })
        );
        rules.set_refresh_delay(None);
        assert_eq!(
            rules.to_value(),
            json!({ "all": [ { "is": { "loved": true } } ] })
        );
        assert!(!rules.carries_refresh_delay());
    }

    #[test]
    fn refresh_delay_valid_warns_only_on_a_known_old_server() {
        let diags = refresh_diags(Some("1d"), caps_063());
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].severity, Severity::Warning);
        assert_eq!(
            diags[0].message,
            "This server ignores the refresh delay (needs Navidrome 0.64+)"
        );
        assert!(refresh_diags(Some("1d"), caps_064()).is_empty());
        assert!(refresh_diags(Some("1d"), ServerCaps::default()).is_empty());
        assert!(refresh_diags(None, caps_063()).is_empty());
        assert!(refresh_diags(None, caps_064()).is_empty());
        // The server treats "" as unset.
        assert!(refresh_diags(Some(""), caps_064()).is_empty());
        assert!(refresh_diags(Some(""), caps_063()).is_empty());
    }

    /// The preview body is `to_value` minus `refreshDelay` only; everything
    /// else (offset, unknown keys) stays. `to_value` itself still carries it.
    #[test]
    fn preview_value_drops_only_the_refresh_delay() {
        let v = json!({
            "all": [
                { "is": { "rating": 5 } },
                { "futureOp": { "novelty": 1 } },
                { "startsWith": { "title": "A" } }
            ],
            "sort": "+rating,-year",
            "limit": 42,
            "limitPercent": 10,
            "offset": 5,
            "refreshDelay": "8h",
            "someFutureKey": { "nested": [1, 2, 3] }
        });
        let rules = SmartRules::parse(&v);
        assert_eq!(rules.to_value(), v, "to_value unchanged");
        let mut expected = v;
        expected
            .as_object_mut()
            .expect("object")
            .remove("refreshDelay");
        assert_eq!(rules.to_preview_value(), expected);
        assert!(rules.extra.contains_key("someFutureKey"), "extra untouched");

        // A non-string delay rides `extra` under its source spelling; the
        // preview drops it the same case-insensitive way parse matched it.
        let odd = json!({ "all": [ { "is": { "loved": true } } ], "RefreshDelay": 5 });
        let rules = SmartRules::parse(&odd);
        assert_eq!(rules.to_value(), odd);
        assert_eq!(
            rules.to_preview_value(),
            json!({ "all": [ { "is": { "loved": true } } ] })
        );

        // Without a delay the two bodies are equal.
        let plain = json!({ "all": [ { "is": { "loved": true } } ], "limit": 3 });
        let rules = SmartRules::parse(&plain);
        assert_eq!(rules.to_preview_value(), rules.to_value());
    }

    // --- Registry ---------------------------------------------------------

    #[test]
    fn registry_three_tiers_resolve() {
        let registry = FieldRegistry::with_default_tags();
        assert!(matches!(
            registry.lookup("playcount"),
            Some(FieldKind::Column(d)) if d.class == FieldClass::Number
        ));
        assert!(matches!(
            registry.lookup("LastPlayed"),
            Some(FieldKind::Column(d)) if d.class == FieldClass::Date
        ));
        assert!(matches!(registry.lookup("composer"), Some(FieldKind::Role)));
        assert!(matches!(registry.lookup("genre"), Some(FieldKind::Tag)));
        assert_eq!(registry.lookup("random"), None, "sort-only pseudo-field");
        assert_eq!(registry.lookup("grooviness"), None);
        assert_eq!(ROLE_FIELDS.len(), 14);

        // Every picker quick-row resolves against the registry.
        for name in PICKER_FIELDS {
            assert!(
                registry.lookup(name).is_some(),
                "picker field {name} must resolve"
            );
        }
        // So does every sort quick-field, except the sort-only `random`.
        for name in SORT_QUICK_FIELDS {
            assert!(
                *name == "random" || registry.lookup(name).is_some(),
                "sort field {name} must resolve"
            );
        }
    }

    // --- Presets ----------------------------------------------------------

    /// Every seeded preset builds, validates clean on the owner's caps, and
    /// round-trips through serialization.
    #[test]
    fn seed_presets_build_clean() {
        let registry = FieldRegistry::with_default_tags();
        let ctx = ctx_with(caps_063());
        assert_eq!(SEED_PRESETS.len(), 5);
        for preset in SEED_PRESETS {
            let rules = (preset.build)();
            let diags = validate(&rules, &registry, &ctx);
            assert!(
                errors(&diags).is_empty(),
                "preset {:?} must validate clean, got {:?}",
                preset.name,
                diags
            );
            let v = rules.to_value();
            assert_eq!(
                SmartRules::parse(&v).to_value(),
                v,
                "preset {:?} must round-trip",
                preset.name
            );
        }
        let comeback = SEED_PRESETS
            .iter()
            .find(|p| p.name == "Comeback Queue")
            .expect("present");
        assert_eq!(
            (comeback.build)().max_depth(),
            1,
            "the tiered preset exercises the flat-plus-one render"
        );
    }

    // --- .nsp envelope ----------------------------------------------------

    /// The envelope split (name/comment/public out, criteria kept) against
    /// the owner's live movie_tv_soundtracks.nsp shape, with comments and
    /// the cap exercised.
    #[test]
    fn nsp_envelope_parse_matrix() {
        let fixture = br#"{
            // film & tv soundtracks
            "name": "Movie & TV Soundtracks",
            "comment": "smart playlist - Film & TV soundtracks/scores",
            "all": [
                { "any": [ { "is": { "genre": "Soundtrack" } } ] },
                { "isNot": { "genre": "Video Game Music" } }
            ],
            "sort": "album,discnumber,tracknumber", /* multi-key */
            "order": "asc",
            "limit": 1000
        }"#;
        let env = parse_nsp_envelope(fixture).expect("fixture parses");
        assert_eq!(env.name.as_deref(), Some("Movie & TV Soundtracks"));
        assert!(env.comment.as_deref().is_some_and(|c| c.contains("scores")));
        assert_eq!(env.public, None);
        assert!(env.criteria.get("name").is_none(), "metadata split out");
        assert!(env.criteria.get("all").is_some(), "criteria kept");
        assert_eq!(env.criteria["sort"], "album,discnumber,tracknumber");
        // The criteria round-trips through the typed model.
        let rules = SmartRules::parse(&env.criteria);
        assert_eq!(rules.to_value(), env.criteria);

        // Failure lanes carry the user-facing reasons.
        assert_eq!(
            parse_nsp_envelope(b"not json").unwrap_err(),
            "couldn't parse JSON"
        );
        assert_eq!(
            parse_nsp_envelope(b"{ \"name\": \"x\" }").unwrap_err(),
            "no rules object found"
        );
        let big = vec![b' '; NSP_MAX_BYTES + 1];
        assert_eq!(parse_nsp_envelope(&big).unwrap_err(), "file exceeds 100 KB");

        // Comment markers INSIDE strings survive the strip.
        let tricky =
            br#"{ "all": [ { "contains": { "comment": "http://x // not a comment" } } ] }"#;
        let env = parse_nsp_envelope(tricky).expect("string-embedded slashes survive");
        assert!(
            env.criteria
                .to_string()
                .contains("http://x // not a comment"),
            "the in-string content must be untouched"
        );

        // Non-ASCII content survives byte-for-byte (the `byte as char`
        // regression mojibaked multi-byte UTF-8).
        let unicode = "{ \"name\": \"Café Motörhead 音楽 🎸\", \
             \"all\": [ { \"is\": { \"genre\": \"Métal\" } } ] }";
        let env = parse_nsp_envelope(unicode.as_bytes()).expect("utf-8 parses");
        assert_eq!(env.name.as_deref(), Some("Café Motörhead 音楽 🎸"));
        assert_eq!(env.criteria["all"][0]["is"]["genre"], "Métal");
    }

    // --- TagDiscovery -----------------------------------------------------

    #[test]
    fn tag_discovery_orders_values_by_song_count() {
        let d = TagDiscovery::from_rows(vec![
            ("genre".to_owned(), "Rock".to_owned(), 10),
            ("genre".to_owned(), "Black Metal".to_owned(), 400),
            ("Mood".to_owned(), "calm".to_owned(), 3),
        ]);
        assert_eq!(d.tag_names, vec!["genre", "mood"]);
        assert_eq!(
            d.values_by_tag["genre"],
            vec!["Black Metal".to_owned(), "Rock".to_owned()]
        );
    }

    // --- Property: serialize→parse fixpoint -------------------------------

    mod prop {
        // Disambiguate `prop`: the glob above AND `super::*` (whose parent also
        // globs proptest's prelude) both re-export proptest's `prop` module, so
        // `#[deny(ambiguous_glob_imports)]` — a future-incompat lint that is a
        // hard error on newer rustc (CI), only a warning on 1.95.0 — rejects it.
        // An explicit import wins over the globs and resolves the ambiguity.
        use proptest::prelude::{prop, *};

        use super::*;

        fn arb_leaf() -> impl Strategy<Value = CriteriaNode> {
            let ops = prop::sample::select(RuleOperator::ALL.to_vec());
            let fields = prop::sample::select(vec![
                "title",
                "rating",
                "playcount",
                "lastplayed",
                "genre",
                "loved",
            ]);
            (ops, fields, 0i64..1000).prop_map(|(op, field, n)| {
                CriteriaNode::Leaf(RuleLeaf::new(op, field, serde_json::json!(n)))
            })
        }

        fn arb_rules() -> impl Strategy<Value = SmartRules> {
            (
                prop::collection::vec(arb_leaf(), 1..5),
                prop::collection::vec(arb_leaf(), 0..3),
                prop::bool::ANY,
                prop::option::of(1u64..5000),
                prop::option::of(1u64..100),
            )
                .prop_map(|(leaves, group_leaves, any, limit, pct)| {
                    let mut rules = SmartRules::new_empty();
                    let mut root = CriteriaGroup::new(if any {
                        Conjunction::Any
                    } else {
                        Conjunction::All
                    });
                    root.nodes = leaves;
                    if !group_leaves.is_empty() {
                        let mut group = CriteriaGroup::new(Conjunction::All);
                        group.nodes = group_leaves;
                        root.nodes.push(CriteriaNode::Group(group));
                    }
                    rules.root = Some(root);
                    rules.limit = limit;
                    rules.limit_percent = pct;
                    rules.sort = SortSpec {
                        raw: None,
                        keys: vec![SortKey {
                            field: "playcount".into(),
                            descending: true,
                        }],
                    };
                    rules
                })
        }

        /// One `<digits>[.<digits>]<unit>` term, bounded so four of them
        /// stay far below the i64-nanosecond ceiling.
        fn arb_delay_term() -> impl Strategy<Value = String> {
            let units = prop::sample::select(vec![
                "w", "d", "h", "m", "s", "ms", "us", "\u{b5}s", "\u{3bc}s", "ns",
            ]);
            (0u32..1000, prop::option::of(0u32..1000), units).prop_map(|(int, frac, unit)| {
                match frac {
                    Some(f) => format!("{int}.{f}{unit}"),
                    None => format!("{int}{unit}"),
                }
            })
        }

        proptest! {
            /// Any delay built from the grammar's terms is accepted.
            #[test]
            fn refresh_delay_grammar_terms_are_accepted(
                terms in prop::collection::vec(arb_delay_term(), 1..5)
            ) {
                let delay = terms.concat();
                prop_assert!(is_valid_refresh_delay(&delay), "{:?}", delay);
            }

            /// to_value → parse → to_value is a fixpoint for arbitrary
            /// well-formed rule trees.
            #[test]
            fn serialize_parse_fixpoint(rules in arb_rules()) {
                let v1 = rules.to_value();
                let v2 = SmartRules::parse(&v1).to_value();
                prop_assert_eq!(v1, v2);
            }
        }
    }
}
