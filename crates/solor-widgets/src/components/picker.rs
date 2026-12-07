//! Shared filtering, relevance ranking, grouping, and keyboard stepping helpers for picker widgets.
use std::collections::HashMap;

use solor::SharedString;

/// Display row produced by [`filter_and_group`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PickerRow {
    /// Section header naming a non-empty group.
    Group(SharedString),
    /// Index into the picker's source items slice.
    Item(usize),
}

/// Stable virtual-list key distinguishing items across list generations and group headers.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PickerRowKey {
    /// Group header row key.
    Group { generation: u64, name: SharedString },
    /// Item row key.
    Item { generation: u64, index: usize },
}

/// Result of filtering and grouping picker candidates for a query.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FilteredPicker {
    /// Flattened display rows in visual order (group headers interleaved with item indices).
    pub rows: Vec<PickerRow>,
    /// Pairs of `(item_index, visual_row_index)` for enabled, interactive items in display order.
    pub enabled: Vec<(usize, usize)>,
}

/// Borrowed candidate descriptor passed into [`filter_and_group`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct PickerCandidate<'a> {
    pub label: &'a str,
    pub description: Option<&'a str>,
    pub keywords: &'a str,
    pub group: Option<&'a SharedString>,
    pub disabled: bool,
}

/// Scores a single candidate against whitespace-split lowercase `query_tokens`.
///
/// Every token must match at least one field (`label`, `description`, or `keywords`), otherwise
/// `None` is returned. Higher scores rank closer matches (exact or prefix label hits) first.
pub(crate) fn score_query_match(
    full_query: &str,
    query_tokens: &[&str],
    label: &str,
    description: Option<&str>,
    keywords: &str,
) -> Option<i32> {
    if query_tokens.is_empty() {
        return Some(0);
    }

    let label_lc = label.to_lowercase();
    let desc_lc = description.unwrap_or("").to_lowercase();
    let keywords_lc = keywords.to_lowercase();

    let mut score = 0i32;
    if !full_query.is_empty() {
        if label_lc == full_query {
            score += 1000;
        } else if label_lc.starts_with(full_query) {
            score += 500;
        }
    }

    for &token in query_tokens {
        let in_label_prefix = label_lc.starts_with(token);
        let in_label = in_label_prefix || label_lc.contains(token);
        let in_desc = desc_lc.contains(token);
        let in_keywords = keywords_lc.contains(token);
        if !in_label && !in_desc && !in_keywords {
            return None;
        }
        if in_label_prefix {
            score += 120;
        } else if in_label {
            score += 80;
        }
        if in_desc {
            score += 30;
        }
        if in_keywords {
            score += 20;
        }
    }

    Some(score)
}

/// Filters, scores, and groups `items` while preserving first-seen group ordering.
///
/// When `filtering` is `false` (for application-supplied search results) or the query is empty,
/// all items are retained in their original per-group order. When `loading` is `true`, items remain
/// non-interactive (`enabled` is left empty).
pub(crate) fn filter_and_group<'a>(
    items: impl Iterator<Item = PickerCandidate<'a>>,
    query: &str,
    filtering: bool,
    loading: bool,
) -> FilteredPicker {
    struct GroupEntry {
        index: usize,
        score: i32,
        disabled: bool,
    }
    type GroupBucket = (Option<SharedString>, Vec<GroupEntry>);

    let query_lc = query.trim().to_lowercase();
    let tokens: Vec<&str> = query_lc.split_whitespace().collect();
    let active_filter = filtering && !tokens.is_empty();

    let mut groups: Vec<GroupBucket> = Vec::new();
    let mut group_positions: HashMap<Option<SharedString>, usize> = HashMap::new();

    for (index, item) in items.enumerate() {
        let score = if active_filter {
            let Some(score) = score_query_match(
                &query_lc,
                &tokens,
                item.label,
                item.description,
                item.keywords,
            ) else {
                continue;
            };
            score
        } else {
            0
        };

        let group_key = item.group.cloned();
        let group_idx = match group_positions.get(&group_key) {
            Some(&pos) => pos,
            None => {
                let pos = groups.len();
                group_positions.insert(group_key.clone(), pos);
                groups.push((group_key, Vec::new()));
                pos
            }
        };
        groups[group_idx].1.push(GroupEntry {
            index,
            score,
            disabled: item.disabled,
        });
    }

    let mut rows = Vec::new();
    let mut enabled = Vec::new();
    for (group, mut entries) in groups {
        if active_filter && entries.len() > 1 {
            // Sort strictly by descending score; `sort_by_key` is stable so equal scores preserve input order.
            entries.sort_by_key(|entry| std::cmp::Reverse(entry.score));
        }
        if let Some(name) = group {
            rows.push(PickerRow::Group(name));
        }
        for entry in entries {
            if !entry.disabled && !loading {
                enabled.push((entry.index, rows.len()));
            }
            rows.push(PickerRow::Item(entry.index));
        }
    }

    FilteredPicker { rows, enabled }
}

/// Steps the active item index within `enabled` without wrapping around edges.
pub(crate) fn step_picker_enabled(
    enabled: &[(usize, usize)],
    current: Option<usize>,
    delta: isize,
) -> Option<(usize, usize)> {
    if enabled.is_empty() {
        return None;
    }
    let pos = current.and_then(|idx| enabled.iter().position(|(item_idx, _)| *item_idx == idx));
    let next = match pos {
        Some(i) => (i as isize + delta).clamp(0, (enabled.len() - 1) as isize) as usize,
        None if delta >= 0 => 0,
        None => enabled.len() - 1,
    };
    Some(enabled[next])
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestItem<'a> {
        label: &'a str,
        desc: Option<&'a str>,
        keywords: &'a str,
        group: Option<SharedString>,
        disabled: bool,
    }

    fn as_candidates<'a>(
        items: &'a [TestItem<'a>],
    ) -> impl Iterator<Item = PickerCandidate<'a>> + 'a {
        items.iter().map(|item| PickerCandidate {
            label: item.label,
            description: item.desc,
            keywords: item.keywords,
            group: item.group.as_ref(),
            disabled: item.disabled,
        })
    }

    #[test]
    fn filter_and_group_ranks_exact_and_prefix_matches_and_preserves_first_seen_groups() {
        let nav = SharedString::from("Navigation");
        let theme = SharedString::from("Theme");
        let items = [
            TestItem {
                label: "Configure Theme",
                desc: Some("Open palette settings"),
                keywords: "color dark",
                group: Some(theme.clone()),
                disabled: false,
            },
            TestItem {
                label: "Go to File",
                desc: Some("Quick open by name"),
                keywords: "search jump",
                group: Some(nav.clone()),
                disabled: false,
            },
            TestItem {
                label: "Theme",
                desc: Some("Switch active color theme"),
                keywords: "mode",
                group: Some(theme.clone()),
                disabled: false,
            },
            TestItem {
                label: "Theme Toggle",
                desc: None,
                keywords: "",
                group: Some(theme),
                disabled: true,
            },
        ];

        let filtered = filter_and_group(as_candidates(&items), "theme", true, false);
        assert_eq!(
            filtered.rows,
            vec![
                PickerRow::Group("Theme".into()),
                PickerRow::Item(2), // exact "Theme" ranks first
                PickerRow::Item(3), // prefix "Theme Toggle" ranks above substring
                PickerRow::Item(0), // substring "Configure Theme"
            ]
        );
        // Item 3 is disabled so it is skipped from `enabled`.
        assert_eq!(filtered.enabled, vec![(2, 1), (0, 3)]);

        // Multi-word AND matching across label + keywords + description.
        let filtered_multi = filter_and_group(as_candidates(&items), "quick jump", true, false);
        assert_eq!(
            filtered_multi.rows,
            vec![PickerRow::Group("Navigation".into()), PickerRow::Item(1)]
        );
        assert_eq!(filtered_multi.enabled, vec![(1, 1)]);
    }

    #[test]
    fn filter_and_group_respects_external_filtering_and_loading_states() {
        let items = [
            TestItem {
                label: "Alpha",
                desc: None,
                keywords: "",
                group: None,
                disabled: false,
            },
            TestItem {
                label: "Beta",
                desc: None,
                keywords: "",
                group: None,
                disabled: false,
            },
        ];

        let external = filter_and_group(as_candidates(&items), "zzz", false, false);
        assert_eq!(external.rows, vec![PickerRow::Item(0), PickerRow::Item(1)]);
        assert_eq!(external.enabled, vec![(0, 0), (1, 1)]);

        let loading = filter_and_group(as_candidates(&items), "", true, true);
        assert!(loading.enabled.is_empty());
    }

    #[test]
    fn step_picker_enabled_clamps_without_wrapping() {
        let enabled = [(2, 1), (0, 3), (5, 4)];
        assert_eq!(step_picker_enabled(&enabled, None, 1), Some((2, 1)));
        assert_eq!(step_picker_enabled(&enabled, None, -1), Some((5, 4)));
        assert_eq!(step_picker_enabled(&enabled, Some(2), -1), Some((2, 1)));
        assert_eq!(step_picker_enabled(&enabled, Some(2), 1), Some((0, 3)));
        assert_eq!(step_picker_enabled(&enabled, Some(0), 1), Some((5, 4)));
        assert_eq!(step_picker_enabled(&enabled, Some(5), 1), Some((5, 4)));
        assert_eq!(step_picker_enabled(&[], Some(0), 1), None);
    }
}
