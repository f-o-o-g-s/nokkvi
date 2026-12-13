---
paths:
  - "src/views/settings/{entries,view,rendering,search_coverage_tests}.rs"
  - "data/src/utils/{fuzzy,setting_keywords}.rs"
---

# Settings Search

Cross-tab search (`search_all_entries`, `entries.rs`) is fuzzy, tokenized and relevance-ranked, not a substring filter: each item is scored across label / curated synonyms (`utils::setting_keywords`) / subtitle / category through `utils::fuzzy`, with clamped tier constants so a strong low-tier match never outranks a higher tier (`BINDING_BASE` lets Hotkeys rows match by key combo). Sections rank by their best item.

- **Tokenized**: `fuzzy::query_match` requires EVERY whitespace token to match (each clearing `is_strong_score`) and scores by the SUM, so word order is irrelevant (`"radio scrobble"` finds "Scrobble Radio"). An exact contiguous phrase takes a fast path so it keeps one highlight span. Search paths call `query_*`; `fuzzy_match` / `is_strong_score` are the single-needle primitives.
- **Per-tier gates**: the prose tiers (subtitle, category, section header) take `contiguous_query_score`, because a subsequence walk across a long sentence matches nearly any query; the tab-name tier takes `prefix_query_score`, because a tab match seeds a baseline for every row in the tab, so a mid-word hit ("lay" in "Playback") is the costliest false positive. Label and keyword tiers stay full-fuzzy, which keeps typo tolerance (`"crssfade"`). Never add a haystack-length term to `is_strong_score`: scores are bounded by NEEDLE length, so a length ramp blanks whole fields (subtitle-only words like `pipewire`, `hyprland`).
- **Coverage is enforced**: `search_coverage_tests.rs` fails when a row has no synonyms, when a `TABLE_KEYS` entry names a row that no longer exists, or when a `category` holds prose instead of a section name. It builds rows from SEVERAL data variants, because many rows render only under a parent toggle and a `Default`-only audit reports them dead. `keyword_table!` emits the lookup and `TABLE_KEYS` from one list.
- A ToggleSet's inner field keys are never searched: the row carries the parent sentinel key (e.g. `__toggle_strip_fields`), so their synonyms belong on the sentinel.
- Match highlighting is computed at render time (`view.rs`) and MUST use the same `fuzzy::query_match` the label tier ranks on, or a row can rank first with nothing highlighted. `rendering.rs` skips out-of-order / overlapping spans; `coalesce` guarantees none arrive.
