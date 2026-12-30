//! Utilities — artwork URLs, formatters, fuzzy search, scaling, paths, URL redaction,
//! block reorder, duplicate detection, NaN-safe config clamps, HTML to plain text

pub mod artwork_url;
pub(crate) mod base64;
pub mod calendar;
pub(crate) mod clamp;
pub mod cycle;
pub mod dedupe;
pub mod formatters;
pub mod fuzzy;
pub(crate) mod hash;
pub mod html;
pub mod http;
pub mod noun;
pub mod paths;
pub mod redirects;
pub mod reorder;
pub mod scale;
pub mod search;
pub mod server_url;
pub mod setting_keywords;
pub mod thumbhash;
pub mod url_redaction;
