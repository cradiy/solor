//! Single-line placement along a container's selected main axis.
use super::engine::{ItemQuery, MeasuredItem};
use super::{
    ContainingBlock, LayoutContext, LayoutError, LayoutNode, LayoutOutput, Margin, Margins,
    MeasureContext, Metrics, Origin, Pixels, Query, Result, Size, px,
};
use crate::column::horizontal_margin;
use crate::style::{Align, Distribution, FlexWrap};
use std::ops::Range;
mod grow;
mod shrink;
use grow::Growth;
use shrink::{Shrink, ShrinkPlan};

/// Main axis and placement order for a container's children.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexDirection {
    /// Place children from left to right.
    Row,
    /// Place children from right to left.
    RowReverse,
    /// Place children from top to bottom.
    Column,
    /// Place children from bottom to top.
    ColumnReverse,
}

impl FlexDirection {
    fn is_row(self) -> bool {
        matches!(self, Self::Row | Self::RowReverse)
    }

    fn main_axis(self, size: Size, margins: Margins) -> (Pixels, Margin, Margin) {
        match self {
            Self::Row => (size.width, margins.left, margins.right),
            Self::RowReverse => (size.width, margins.right, margins.left),
            Self::Column => (size.height, margins.top, margins.bottom),
            Self::ColumnReverse => (size.height, margins.bottom, margins.top),
        }
    }
}

/// Measures and places one or more lines of children in declaration order.
pub struct FlexLayout {
    /// Axis and starting edge.
    pub direction: FlexDirection,
    /// Space between adjacent items along the main axis.
    pub gap: Pixels,
    /// Space between wrapped lines along the cross axis.
    pub cross_gap: Pixels,
    /// Line-wrapping policy when items exceed the container's main axis.
    pub wrap: FlexWrap,
    /// Distribution of space left on the main axis.
    pub justify_content: Distribution,
    /// Default cross-axis alignment for items in this line.
    pub align_items: Align,
}

fn add(a: Pixels, b: Pixels) -> Result<Pixels> {
    a.checked_add(b).ok_or(LayoutError::InvalidSize)
}

fn shares_row_baseline(align: Align, margins: Margins) -> bool {
    align == Align::Baseline && margins.top != Margin::Auto && margins.bottom != Margin::Auto
}

fn include_max(maximum: &mut Option<Pixels>, value: Pixels) {
    *maximum = Some(maximum.map_or(value, |previous| previous.max(value)));
}

impl FlexLayout {
    fn measure_row(&self, cx: &mut MeasureContext<'_, '_>, query: Query) -> Result<Metrics> {
        let mut size = Size::default();
        let mut first = None;
        let mut has_flexible_items = false;
        let mut ascent = None;
        let mut descent = None;
        let available = match query {
            Query::Exact(width) => Some(width),
            _ => None,
        };
        let mut items = LineItems::new(self, cx.child_count(), available, false);
        for index in 0..cx.child_count() {
            let item = items.item(index, |i, mode| cx.measure_item(i, query, mode))?;
            has_flexible_items |= item.style.is_flexible();
            let (child, margins) = (item.metrics, item.margins);
            let top = margins.top.fixed_or_zero();
            let bottom = margins.bottom.fixed_or_zero();
            if index == 0 {
                first = child.baseline.map(|b| {
                    (
                        b,
                        child.size.height,
                        margins,
                        item.style.alignment(self.align_items),
                    )
                });
            } else {
                size.width = add(size.width, self.gap)?;
            }
            size.width = add(
                size.width,
                add(child.size.width, horizontal_margin(margins)?)?,
            )?;
            size.height = size.height.max(add(add(top, child.size.height)?, bottom)?);
            if shares_row_baseline(item.style.alignment(self.align_items), margins) {
                let baseline = child.baseline.unwrap_or(child.size.height);
                include_max(&mut ascent, add(top, baseline)?);
                include_max(&mut descent, add(child.size.height - baseline, bottom)?);
            }
        }
        size.width = query.resolve(size.width.max(px(0.0)));
        if has_flexible_items && available.is_none() {
            // A shrink-wrapped row now has a used width. Measure its line height
            // with percentage bases and flexible sizes resolved at that width.
            cx.set_child_containing_block(ContainingBlock {
                width: Some(size.width),
                height: cx.definite_content_height(),
            });
            return self.measure_row(cx, Query::Exact(size.width));
        }
        if let (Some(above), Some(below)) = (ascent, descent) {
            size.height = size.height.max(add(above, below)?);
        }
        size.height = cx.definite_content_height().unwrap_or(size.height);
        let baseline = if let Some(shared) = ascent {
            Some(shared)
        } else if let Some((local, height, margins, align)) = first {
            Some(add(
                local,
                cross_offset(size.height, height, margins.top, margins.bottom, align)?,
            )?)
        } else {
            None
        };
        Ok(Metrics {
            size,
            baseline: baseline.filter(|b| b.is_extent() && *b <= size.height),
        })
    }

    fn measure_column(&self, cx: &mut MeasureContext<'_, '_>, query: Query) -> Result<Metrics> {
        let mut line = LineTotals::default();
        let mut width = px(0.0);
        let mut first = None;
        let mut has_flexible_items = false;
        let mut items = LineItems::new(self, cx.child_count(), cx.definite_content_height(), false);
        for index in 0..cx.child_count() {
            let item = items.item(index, |i, mode| cx.measure_item(i, query, mode))?;
            has_flexible_items |= item.style.is_flexible();
            let (child, margins) = (item.metrics, item.margins);
            let (extent, before, after) = self.direction.main_axis(child.size, margins);
            line.push(extent, before, after, self.gap)?;
            width = width.max(add(child.size.width, horizontal_margin(margins)?)?);
            if index == 0 {
                first = child.baseline.map(|local| (local, extent, before));
            }
        }
        let height = cx
            .definite_content_height()
            .unwrap_or(line.occupied.max(px(0.0)));
        if has_flexible_items && cx.definite_content_height().is_none() {
            cx.set_child_containing_block(ContainingBlock {
                width: match query {
                    Query::Exact(width) => Some(width),
                    _ => None,
                },
                height: Some(height),
            });
            return self.measure_column(cx, query);
        }
        let baseline = if let Some((local, extent, before)) = first {
            let spacing = line.spacing(add(height, line.occupied * -1.0)?, self.justify_content);
            let start = add(spacing.start, spacing.margin(before))?;
            let y = if self.direction == FlexDirection::ColumnReverse {
                height - add(start, extent)?
            } else {
                start
            };
            Some(add(y, local)?)
        } else {
            None
        };
        Ok(Metrics {
            size: Size {
                width: query.resolve(width),
                height,
            },
            baseline: baseline.filter(|b| b.is_extent() && *b <= height),
        })
    }

    fn layout_line(&self, cx: &mut LayoutContext<'_, '_>, assigned: Size) -> Result<LayoutOutput> {
        let row = self.direction.is_row();
        let reverse = matches!(
            self.direction,
            FlexDirection::RowReverse | FlexDirection::ColumnReverse
        );
        let main_size = if row { assigned.width } else { assigned.height };
        let query = Query::Exact(assigned.width);
        let mut items = LineItems::new(self, cx.child_count(), Some(main_size), true);
        let mut cursor = px(0.0);
        let mut content = Size::default();
        let mut first_baseline = None;
        let mut shared_baseline = None;
        let mut baseline_items = Vec::new();
        for index in 0..cx.child_count() {
            let item = items.item(index, |i, mode| cx.measure_item(i, query, mode))?;
            let (mut child, margins) = (item.metrics, item.margins);
            let align = item.style.alignment(self.align_items);
            if row
                && align == Align::Stretch
                && item.style.preferred.height.is_none()
                && let (Margin::Fixed(top), Margin::Fixed(bottom)) = (margins.top, margins.bottom)
            {
                let available = assigned.height.saturating_sub(add(top, bottom)?);
                child.size.height = item.stretch_height(available, assigned.height)?;
            }
            let (extent, leading, trailing) = self.direction.main_axis(child.size, margins);
            let spacing = items
                .plan
                .as_ref()
                .map_or_else(LineSpacing::default, |p| p.spacing);
            if index == 0 {
                cursor = spacing.start;
            } else {
                cursor = add(cursor, add(self.gap, spacing.extra_gap)?)?;
            }
            cursor = add(cursor, spacing.margin(leading))?;
            let end = add(cursor, extent)?;
            let main = if reverse { main_size - end } else { cursor };
            let output = cx
                .layout_child(index, child.size)?
                .for_flex_item(child.size);
            let x = if row {
                main
            } else {
                cross_offset(
                    assigned.width,
                    child.size.width,
                    margins.left,
                    margins.right,
                    align,
                )?
            };
            let right = if row {
                spacing.margin(margins.right)
            } else {
                margins.right.fixed_or_zero()
            };
            let bottom = if row {
                margins.bottom.fixed_or_zero()
            } else {
                spacing.margin(margins.bottom)
            };
            let width = add(child.size.width, right)?.max(output.content.width);
            let height = add(child.size.height, bottom)?.max(output.content.height);
            content.width = content.width.max(add(x, width)?);
            if row && shares_row_baseline(align, margins) {
                let local = output.baseline.unwrap_or(child.size.height);
                include_max(
                    &mut shared_baseline,
                    add(margins.top.fixed_or_zero(), local)?,
                );
                baseline_items.push((index, x, local, height));
            } else {
                let y = if row {
                    cross_offset(
                        assigned.height,
                        child.size.height,
                        margins.top,
                        margins.bottom,
                        align,
                    )?
                } else {
                    main
                };
                cx.place_child(index, Origin { x, y })?;
                content.height = content.height.max(add(y, height)?);
                if index == 0 {
                    first_baseline = output.baseline.map(|b| add(y, b)).transpose()?;
                }
            }
            cursor = add(end, spacing.margin(trailing))?;
        }
        if let Some(shared) = shared_baseline {
            // A child's final layout can report a different baseline from its preferred measurement.
            for (index, x, local, height) in baseline_items {
                let y = shared - local;
                cx.place_child(index, Origin { x, y })?;
                content.height = content.height.max(add(y, height)?);
            }
        }
        Ok(LayoutOutput {
            content,
            baseline: shared_baseline
                .or(first_baseline)
                .filter(|b| b.is_extent() && *b <= content.height),
        })
    }

    fn resolve_wrapped_line(
        &self,
        items: &[MeasuredItem],
        range: Range<usize>,
        available: Option<Pixels>,
        positioning: bool,
    ) -> Result<(Option<Allocation>, LineSpacing, Vec<Pixels>)> {
        let bases: Vec<Pixels> = items[range.clone()]
            .iter()
            .map(|item| {
                let (base, _, _) = self.direction.main_axis(item.metrics.size, item.margins);
                base
            })
            .collect();

        let Some(available) = available else {
            return Ok((None, LineSpacing::default(), bases));
        };

        let mut line = LineTotals::default();
        let mut growth = Growth::default();
        let mut shrink = Shrink::default();
        let mut has_flexible = false;
        let mut needs_spacing = false;
        for (item, &base) in items[range.clone()].iter().zip(&bases) {
            let (_, before, after) = self.direction.main_axis(item.metrics.size, item.margins);
            line.push(base, before, after, self.gap)?;
            growth.push(item.style.grow, base, item.main_limits.upper());
            shrink.push(base, item);
            has_flexible |= item.style.is_flexible();
            needs_spacing |= positioning
                && (!matches!(
                    self.justify_content,
                    Distribution::Start | Distribution::Stretch
                ) || before == Margin::Auto
                    || after == Margin::Auto);
        }

        if !has_flexible && !needs_spacing {
            return Ok((None, LineSpacing::default(), bases));
        }

        let free = add(available, line.occupied * -1.0)?;
        let (allocation, remaining) = if free < px(0.0) {
            let (plan, remaining) = shrink.resolve(free * -1.0);
            (Allocation::Shrink(plan), remaining)
        } else {
            let (unit, remaining) = growth.resolve(free);
            (Allocation::Grow(unit), remaining)
        };
        let spacing = line.spacing(remaining, self.justify_content);

        let mut resolved = Vec::with_capacity(bases.len());
        for (item, &base) in items[range].iter().zip(&bases) {
            let used = match allocation {
                Allocation::Shrink(plan) => plan.extent(base, item),
                Allocation::Grow(unit) if unit > 0.0 && item.style.grow > 0.0 => {
                    let grown = f64::from(base) + unit * f64::from(item.style.grow);
                    px(item
                        .main_limits
                        .upper()
                        .map_or(grown, |max| grown.min(f64::from(max)))
                        as f32)
                }
                Allocation::Grow(_) => base,
            };
            if !used.is_extent() {
                return Err(LayoutError::InvalidSize);
            }
            resolved.push(used);
        }

        Ok((Some(allocation), spacing, resolved))
    }

    fn partition_lines(
        &self,
        items: &[MeasuredItem],
        available: Option<Pixels>,
    ) -> Result<Vec<Range<usize>>> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let Some(available) = available else {
            return Ok(std::iter::once(0..items.len()).collect());
        };
        let mut lines = Vec::new();
        let mut start = 0;
        let mut used = px(0.0);
        for (index, item) in items.iter().enumerate() {
            let (base, before, after) = self.direction.main_axis(item.metrics.size, item.margins);
            let outer = add(add(base, before.fixed_or_zero())?, after.fixed_or_zero())?;
            if index == start {
                used = outer;
                continue;
            }
            let candidate = add(add(used, self.gap)?, outer)?;
            if candidate > available {
                lines.push(start..index);
                start = index;
                used = outer;
            } else {
                used = candidate;
            }
        }
        lines.push(start..items.len());
        Ok(lines)
    }

    fn measure_row_wrapped(
        &self,
        cx: &mut MeasureContext<'_, '_>,
        query: Query,
    ) -> Result<Metrics> {
        let count = cx.child_count();
        let available = match query {
            Query::Exact(width) | Query::AtMost(width) => Some(width),
            Query::Natural => None,
        };
        let basis_mode = if available.is_some() {
            ItemQuery::RowBasis
        } else {
            ItemQuery::Row(None)
        };
        let mut items = Vec::with_capacity(count);
        for index in 0..count {
            items.push(cx.measure_item(index, query, basis_mode)?);
        }

        let lines = self.partition_lines(&items, available)?;
        let mut max_width = px(0.0);
        let mut total_height = px(0.0);
        let mut first_line_baseline = None;

        for (line_idx, range) in lines.iter().cloned().enumerate() {
            let (_alloc, _spacing, used_widths) =
                self.resolve_wrapped_line(&items, range.clone(), available, false)?;
            let mut line_width = px(0.0);
            let mut line_height = px(0.0);
            let mut ascent = None;
            let mut descent = None;
            let mut first = None;

            for (offset, index) in range.clone().enumerate() {
                let (base, _, _) = self
                    .direction
                    .main_axis(items[index].metrics.size, items[index].margins);
                let used = used_widths[offset];
                if used != base || items[index].basis_only {
                    items[index] = cx.measure_item(index, query, ItemQuery::Row(Some(used)))?;
                }
                let item = &items[index];
                let (child, margins) = (item.metrics, item.margins);
                let top = margins.top.fixed_or_zero();
                let bottom = margins.bottom.fixed_or_zero();
                if offset > 0 {
                    line_width = add(line_width, self.gap)?;
                }
                line_width = add(
                    line_width,
                    add(child.size.width, horizontal_margin(margins)?)?,
                )?;
                line_height = line_height.max(add(add(top, child.size.height)?, bottom)?);
                if offset == 0 {
                    first = child.baseline.map(|b| {
                        (
                            b,
                            child.size.height,
                            margins,
                            item.style.alignment(self.align_items),
                        )
                    });
                }
                if shares_row_baseline(item.style.alignment(self.align_items), margins) {
                    let baseline = child.baseline.unwrap_or(child.size.height);
                    include_max(&mut ascent, add(top, baseline)?);
                    include_max(&mut descent, add(child.size.height - baseline, bottom)?);
                }
            }

            if let (Some(above), Some(below)) = (ascent, descent) {
                line_height = line_height.max(add(above, below)?);
            }
            max_width = max_width.max(line_width);
            if line_idx > 0 {
                total_height = add(total_height, self.cross_gap)?;
            }
            if line_idx == 0 && self.wrap == FlexWrap::Wrap {
                let local_baseline = if let Some(shared) = ascent {
                    Some(shared)
                } else if let Some((local, height, margins, align)) = first {
                    Some(add(
                        local,
                        cross_offset(line_height, height, margins.top, margins.bottom, align)?,
                    )?)
                } else {
                    None
                };
                first_line_baseline = local_baseline;
            }
            total_height = add(total_height, line_height)?;
        }

        let size = Size {
            width: query.resolve(max_width.max(px(0.0))),
            height: cx
                .definite_content_height()
                .unwrap_or(total_height.max(px(0.0))),
        };
        Ok(Metrics {
            size,
            baseline: first_line_baseline.filter(|b| b.is_extent() && *b <= size.height),
        })
    }

    fn measure_column_wrapped(
        &self,
        cx: &mut MeasureContext<'_, '_>,
        query: Query,
    ) -> Result<Metrics> {
        let Some(available) = cx.definite_content_height() else {
            return self.measure_column(cx, query);
        };
        let count = cx.child_count();
        let mode = ItemQuery::Column(self.align_items, None);
        let mut items = Vec::with_capacity(count);
        for index in 0..count {
            items.push(cx.measure_item(index, query, mode)?);
        }

        let lines = self.partition_lines(&items, Some(available))?;
        let mut total_width = px(0.0);
        let mut first_col_baseline = None;

        for (col_idx, range) in lines.iter().cloned().enumerate() {
            let (_alloc, spacing, used_heights) =
                self.resolve_wrapped_line(&items, range.clone(), Some(available), false)?;
            let mut col_width = px(0.0);
            let mut col_height = px(0.0);
            let mut first = None;

            for (offset, index) in range.clone().enumerate() {
                let (base, _, _) = self
                    .direction
                    .main_axis(items[index].metrics.size, items[index].margins);
                let used = used_heights[offset];
                if used != base {
                    items[index] = cx.measure_item(
                        index,
                        query,
                        ItemQuery::Column(self.align_items, Some(used)),
                    )?;
                }
                let item = &items[index];
                let (child, margins) = (item.metrics, item.margins);
                let (extent, before, _) = self.direction.main_axis(child.size, margins);
                if offset > 0 {
                    col_height = add(col_height, self.gap)?;
                }
                col_height = add(
                    col_height,
                    add(
                        child.size.height,
                        add(margins.top.fixed_or_zero(), margins.bottom.fixed_or_zero())?,
                    )?,
                )?;
                col_width = col_width.max(add(child.size.width, horizontal_margin(margins)?)?);
                if offset == 0 {
                    first = child.baseline.map(|local| (local, extent, before));
                }
            }

            if col_idx > 0 {
                total_width = add(total_width, self.cross_gap)?;
            }
            if col_idx == 0
                && self.wrap == FlexWrap::Wrap
                && let Some((local, extent, before)) = first
            {
                let start = add(spacing.start, spacing.margin(before))?;
                let y = if self.direction == FlexDirection::ColumnReverse {
                    available - add(start, extent)?
                } else {
                    start
                };
                first_col_baseline = Some(add(y, local)?);
            }
            total_width = add(total_width, col_width)?;
        }

        Ok(Metrics {
            size: Size {
                width: query.resolve(total_width.max(px(0.0))),
                height: available,
            },
            baseline: first_col_baseline.filter(|b| b.is_extent() && *b <= available),
        })
    }

    fn layout_row_wrapped(
        &self,
        cx: &mut LayoutContext<'_, '_>,
        assigned: Size,
    ) -> Result<LayoutOutput> {
        let count = cx.child_count();
        let reverse = self.direction == FlexDirection::RowReverse;
        let query = Query::Exact(assigned.width);
        let mut items = Vec::with_capacity(count);
        for index in 0..count {
            items.push(cx.measure_item(index, query, ItemQuery::RowBasis)?);
        }

        let lines = self.partition_lines(&items, Some(assigned.width))?;
        let mut content = Size::default();
        let mut cross_cursor = px(0.0);
        let mut first_line_baseline = None;

        for (line_idx, range) in lines.iter().cloned().enumerate() {
            let (_alloc, spacing, used_widths) =
                self.resolve_wrapped_line(&items, range.clone(), Some(assigned.width), true)?;
            let mut line_indices = Vec::with_capacity(range.len());
            let mut line_height = px(0.0);
            let mut shared_baseline = None;

            for (offset, index) in range.clone().enumerate() {
                let (base, _, _) = self
                    .direction
                    .main_axis(items[index].metrics.size, items[index].margins);
                let used = used_widths[offset];
                if used != base || items[index].basis_only {
                    items[index] = cx.measure_item(index, query, ItemQuery::Row(Some(used)))?;
                }
                let item = &items[index];
                let margins = item.margins;
                let align = item.style.alignment(self.align_items);
                line_height = line_height.max(add(
                    add(margins.top.fixed_or_zero(), item.metrics.size.height)?,
                    margins.bottom.fixed_or_zero(),
                )?);
                line_indices.push((index, align));
            }

            if line_idx > 0 {
                cross_cursor = add(cross_cursor, self.cross_gap)?;
            }
            let line_y = if self.wrap == FlexWrap::WrapReverse {
                assigned.height - add(cross_cursor, line_height)?
            } else {
                cross_cursor
            };

            let mut cursor = spacing.start;
            let mut baseline_items = Vec::new();
            let mut line_first_baseline = None;

            for (offset, (index, align)) in line_indices.into_iter().enumerate() {
                let item = &items[index];
                let (mut child, margins) = (item.metrics, item.margins);
                if align == Align::Stretch
                    && item.style.preferred.height.is_none()
                    && let (Margin::Fixed(top), Margin::Fixed(bottom)) =
                        (margins.top, margins.bottom)
                {
                    let available = line_height.saturating_sub(add(top, bottom)?);
                    child.size.height = item.stretch_height(available, assigned.height)?;
                }
                let (extent, leading, trailing) = self.direction.main_axis(child.size, margins);
                if offset > 0 {
                    cursor = add(cursor, add(self.gap, spacing.extra_gap)?)?;
                }
                cursor = add(cursor, spacing.margin(leading))?;
                let end = add(cursor, extent)?;
                let x = if reverse {
                    assigned.width - end
                } else {
                    cursor
                };
                let output = cx
                    .layout_child(index, child.size)?
                    .for_flex_item(child.size);
                let right = spacing.margin(margins.right);
                let bottom = margins.bottom.fixed_or_zero();
                let width = add(child.size.width, right)?.max(output.content.width);
                let height = add(child.size.height, bottom)?.max(output.content.height);
                content.width = content.width.max(add(x, width)?);

                if shares_row_baseline(align, margins) {
                    let local = output.baseline.unwrap_or(child.size.height);
                    include_max(
                        &mut shared_baseline,
                        add(margins.top.fixed_or_zero(), local)?,
                    );
                    baseline_items.push((index, x, local, height));
                } else {
                    let local_y = cross_offset(
                        line_height,
                        child.size.height,
                        margins.top,
                        margins.bottom,
                        align,
                    )?;
                    let y = add(line_y, local_y)?;
                    cx.place_child(index, Origin { x, y })?;
                    content.height = content.height.max(add(y, height)?);
                    if offset == 0 {
                        line_first_baseline = output.baseline.map(|b| add(y, b)).transpose()?;
                    }
                }
                cursor = add(end, spacing.margin(trailing))?;
            }

            if let Some(shared) = shared_baseline {
                for (index, x, local, height) in baseline_items {
                    let y = add(line_y, shared - local)?;
                    cx.place_child(index, Origin { x, y })?;
                    content.height = content.height.max(add(y, height)?);
                }
                if line_idx == 0 && self.wrap == FlexWrap::Wrap {
                    first_line_baseline = Some(add(line_y, shared)?);
                }
            } else if line_idx == 0 && self.wrap == FlexWrap::Wrap {
                first_line_baseline = line_first_baseline;
            }

            cross_cursor = add(cross_cursor, line_height)?;
        }

        Ok(LayoutOutput {
            content,
            baseline: first_line_baseline.filter(|b| b.is_extent() && *b <= content.height),
        })
    }

    fn layout_column_wrapped(
        &self,
        cx: &mut LayoutContext<'_, '_>,
        assigned: Size,
    ) -> Result<LayoutOutput> {
        let count = cx.child_count();
        let reverse = self.direction == FlexDirection::ColumnReverse;
        let query = Query::Exact(assigned.width);
        let mode = ItemQuery::Column(self.align_items, None);
        let mut items = Vec::with_capacity(count);
        for index in 0..count {
            items.push(cx.measure_item(index, query, mode)?);
        }

        let lines = self.partition_lines(&items, Some(assigned.height))?;
        let mut content = Size::default();
        let mut cross_cursor = px(0.0);
        let mut first_baseline = None;

        for (col_idx, range) in lines.iter().cloned().enumerate() {
            let (_alloc, spacing, used_heights) =
                self.resolve_wrapped_line(&items, range.clone(), Some(assigned.height), true)?;
            let mut col_indices = Vec::with_capacity(range.len());
            let mut col_width = px(0.0);

            for (offset, index) in range.clone().enumerate() {
                let (base, _, _) = self
                    .direction
                    .main_axis(items[index].metrics.size, items[index].margins);
                let used = used_heights[offset];
                if used != base {
                    items[index] = cx.measure_item(
                        index,
                        query,
                        ItemQuery::Column(self.align_items, Some(used)),
                    )?;
                }
                let item = &items[index];
                let margins = item.margins;
                let align = item.style.alignment(self.align_items);
                col_width = col_width.max(add(
                    add(margins.left.fixed_or_zero(), item.metrics.size.width)?,
                    margins.right.fixed_or_zero(),
                )?);
                col_indices.push((index, align));
            }

            if col_idx > 0 {
                cross_cursor = add(cross_cursor, self.cross_gap)?;
            }
            let col_x = if self.wrap == FlexWrap::WrapReverse {
                assigned.width - add(cross_cursor, col_width)?
            } else {
                cross_cursor
            };

            let mut cursor = spacing.start;
            for (offset, (index, align)) in col_indices.into_iter().enumerate() {
                let item = &items[index];
                let (mut child, margins) = (item.metrics, item.margins);
                if align == Align::Stretch
                    && item.style.preferred.width.is_none()
                    && let (Margin::Fixed(left), Margin::Fixed(right)) =
                        (margins.left, margins.right)
                {
                    let available = col_width.saturating_sub(add(left, right)?);
                    child.size.width = available;
                }
                let (extent, leading, trailing) = self.direction.main_axis(child.size, margins);
                if offset > 0 {
                    cursor = add(cursor, add(self.gap, spacing.extra_gap)?)?;
                }
                cursor = add(cursor, spacing.margin(leading))?;
                let end = add(cursor, extent)?;
                let y = if reverse {
                    assigned.height - end
                } else {
                    cursor
                };
                let x = add(
                    col_x,
                    cross_offset(
                        col_width,
                        child.size.width,
                        margins.left,
                        margins.right,
                        align,
                    )?,
                )?;
                let output = cx
                    .layout_child(index, child.size)?
                    .for_flex_item(child.size);
                let right = margins.right.fixed_or_zero();
                let bottom = spacing.margin(margins.bottom);
                let width = add(child.size.width, right)?.max(output.content.width);
                let height = add(child.size.height, bottom)?.max(output.content.height);
                cx.place_child(index, Origin { x, y })?;
                content.width = content.width.max(add(x, width)?);
                content.height = content.height.max(add(y, height)?);
                if col_idx == 0 && offset == 0 && self.wrap == FlexWrap::Wrap {
                    first_baseline = output.baseline.map(|b| add(y, b)).transpose()?;
                }
                cursor = add(end, spacing.margin(trailing))?;
            }

            cross_cursor = add(cross_cursor, col_width)?;
        }

        Ok(LayoutOutput {
            content,
            baseline: first_baseline.filter(|b| b.is_extent() && *b <= content.height),
        })
    }
}

#[derive(Clone, Copy)]
enum Allocation {
    Grow(f64),
    Shrink(ShrinkPlan),
}

struct LinePlan {
    allocation: Allocation,
    spacing: LineSpacing,
}

struct LineItems<'a> {
    flex: &'a FlexLayout,
    count: usize,
    available: Option<Pixels>,
    positioning: bool,
    plan: Option<LinePlan>,
}

impl<'a> LineItems<'a> {
    fn new(
        flex: &'a FlexLayout,
        count: usize,
        available: Option<Pixels>,
        positioning: bool,
    ) -> Self {
        Self {
            flex,
            count,
            available,
            positioning,
            plan: None,
        }
    }

    fn mode(&self, extent: Option<Pixels>) -> ItemQuery {
        if self.flex.direction.is_row() {
            ItemQuery::Row(extent)
        } else {
            ItemQuery::Column(self.flex.align_items, extent)
        }
    }

    fn item(
        &mut self,
        index: usize,
        mut measure: impl FnMut(usize, ItemQuery) -> Result<MeasuredItem>,
    ) -> Result<MeasuredItem> {
        let mode = if self.available.is_some() && self.flex.direction.is_row() {
            ItemQuery::RowBasis
        } else {
            self.mode(None)
        };
        let item = measure(index, mode)?;
        let Some(available) = self.available else {
            return Ok(item);
        };
        let (base, before, after) = self
            .flex
            .direction
            .main_axis(item.metrics.size, item.margins);
        let needs_spacing = self.positioning
            && (!matches!(
                self.flex.justify_content,
                Distribution::Start | Distribution::Stretch
            ) || before == Margin::Auto
                || after == Margin::Auto);
        if self.plan.is_none() && (item.style.is_flexible() || needs_spacing) {
            let mut line = LineTotals::default();
            let mut growth = Growth::default();
            let mut shrink = Shrink::default();
            for i in 0..self.count {
                let measured;
                let child = if i == index {
                    &item
                } else {
                    measured = measure(i, mode)?;
                    &measured
                };
                let (extent, before, after) = self
                    .flex
                    .direction
                    .main_axis(child.metrics.size, child.margins);
                line.push(extent, before, after, self.flex.gap)?;
                growth.push(child.style.grow, extent, child.main_limits.upper());
                shrink.push(extent, child);
            }
            let free = add(available, line.occupied * -1.0)?;
            let (allocation, remaining) = if free < px(0.0) {
                let (plan, remaining) = shrink.resolve(free * -1.0);
                (Allocation::Shrink(plan), remaining)
            } else {
                let (unit, remaining) = growth.resolve(free);
                (Allocation::Grow(unit), remaining)
            };
            self.plan = Some(LinePlan {
                allocation,
                spacing: line.spacing(remaining, self.flex.justify_content),
            });
        }
        let used = if let Some(plan) = &self.plan {
            match plan.allocation {
                Allocation::Shrink(shrink) => shrink.extent(base, &item),
                Allocation::Grow(unit) if unit > 0.0 && item.style.grow > 0.0 => {
                    let grown = f64::from(base) + unit * f64::from(item.style.grow);
                    px(item
                        .main_limits
                        .upper()
                        .map_or(grown, |max| grown.min(f64::from(max)))
                        as f32)
                }
                Allocation::Grow(_) => base,
            }
        } else {
            base
        };
        if !used.is_extent() {
            return Err(LayoutError::InvalidSize);
        }
        if used != base || item.basis_only {
            return measure(index, self.mode(Some(used)));
        }
        Ok(item)
    }
}

#[derive(Default)]
struct LineTotals {
    count: usize,
    auto_edges: usize,
    occupied: Pixels,
}

impl LineTotals {
    fn push(&mut self, extent: Pixels, before: Margin, after: Margin, gap: Pixels) -> Result<()> {
        if self.count > 0 {
            self.occupied = add(self.occupied, gap)?;
        }
        self.occupied = add(
            add(add(self.occupied, before.fixed_or_zero())?, extent)?,
            after.fixed_or_zero(),
        )?;
        self.auto_edges += usize::from(before == Margin::Auto) + usize::from(after == Margin::Auto);
        self.count += 1;
        Ok(())
    }

    fn spacing(&self, free: Pixels, justify: Distribution) -> LineSpacing {
        let mut spacing = LineSpacing::default();
        if self.auto_edges > 0 && free > px(0.0) {
            spacing.auto_margin = free / self.auto_edges as f32;
        } else {
            let positive = free.max(px(0.0));
            (spacing.start, spacing.extra_gap) = match justify {
                Distribution::Start | Distribution::Stretch => (px(0.0), px(0.0)),
                Distribution::End => (free, px(0.0)),
                Distribution::Center => (free / 2.0, px(0.0)),
                Distribution::SpaceBetween if self.count > 1 => {
                    (px(0.0), positive / (self.count - 1) as f32)
                }
                Distribution::SpaceAround if self.count > 0 => {
                    let share = positive / self.count as f32;
                    (share / 2.0, share)
                }
                Distribution::SpaceEvenly => {
                    let share = positive / (self.count as f32 + 1.0);
                    (share, share)
                }
                _ => (px(0.0), px(0.0)),
            };
        }
        spacing
    }
}

#[derive(Clone, Copy, Default)]
struct LineSpacing {
    start: Pixels,
    extra_gap: Pixels,
    auto_margin: Pixels,
}

impl LineSpacing {
    fn margin(self, margin: Margin) -> Pixels {
        match margin {
            Margin::Fixed(value) => value,
            Margin::Auto => self.auto_margin,
        }
    }
}

fn cross_offset(
    available: Pixels,
    size: Pixels,
    leading: Margin,
    trailing: Margin,
    align: Align,
) -> Result<Pixels> {
    let start = leading.fixed_or_zero();
    if trailing == Margin::Auto && leading != Margin::Auto {
        return Ok(start);
    }
    if leading == Margin::Auto {
        let free = available.saturating_sub(add(size, trailing.fixed_or_zero())?);
        return Ok(if trailing == Margin::Auto {
            free / 2.0
        } else {
            free
        });
    }
    match align {
        Align::Center | Align::End => {
            let end = available - add(size, trailing.fixed_or_zero())?;
            Ok(if align == Align::Center {
                start * 0.5 + end * 0.5
            } else {
                end
            })
        }
        _ => Ok(start),
    }
}

impl LayoutNode for FlexLayout {
    fn measure(&mut self, cx: &mut MeasureContext<'_, '_>, query: Query) -> Result<Metrics> {
        match (self.direction, self.wrap) {
            (FlexDirection::Column | FlexDirection::ColumnReverse, FlexWrap::NoWrap) => {
                self.measure_column(cx, query)
            }
            (FlexDirection::Row | FlexDirection::RowReverse, FlexWrap::NoWrap) => {
                self.measure_row(cx, query)
            }
            (FlexDirection::Column | FlexDirection::ColumnReverse, _) => {
                self.measure_column_wrapped(cx, query)
            }
            (FlexDirection::Row | FlexDirection::RowReverse, _) => {
                self.measure_row_wrapped(cx, query)
            }
        }
    }

    fn layout(&mut self, cx: &mut LayoutContext<'_, '_>, assigned: Size) -> Result<LayoutOutput> {
        if self.wrap == FlexWrap::NoWrap {
            return self.layout_line(cx, assigned);
        }
        if self.direction.is_row() {
            self.layout_row_wrapped(cx, assigned)
        } else {
            self.layout_column_wrapped(cx, assigned)
        }
    }

    fn inspect(&self, _inline_width: Option<Pixels>) -> Option<crate::inspect::LayoutInspectInfo> {
        Some(crate::inspect::LayoutInspectInfo {
            kind: crate::inspect::InspectorNodeKind::Div,
            flex: Some(crate::inspect::InspectorFlexStyle {
                direction: self.direction,
                gap: self.gap,
                cross_gap: self.cross_gap,
                wrap: self.wrap,
                justify_content: self.justify_content,
                align_items: self.align_items,
            }),
            ..Default::default()
        })
    }

    fn apply_inspect_edit(&mut self, edit: &crate::inspect::LayoutInspectEdit) -> bool {
        let mut changed = false;
        if let Some(dir) = edit.flex_direction
            && self.direction != dir
        {
            self.direction = dir;
            changed = true;
        }
        if let Some(wrap) = edit.flex_wrap
            && self.wrap != wrap
        {
            self.wrap = wrap;
            changed = true;
        }
        if let Some(gap) = edit.gap
            && self.gap != gap
        {
            self.gap = gap;
            changed = true;
        }
        if let Some(cross_gap) = edit.cross_gap
            && self.cross_gap != cross_gap
        {
            self.cross_gap = cross_gap;
            changed = true;
        }
        if let Some(align) = edit.align_items
            && self.align_items != align
        {
            self.align_items = align;
            changed = true;
        }
        if let Some(justify) = edit.justify_content
            && self.justify_content != justify
        {
            self.justify_content = justify;
            changed = true;
        }
        changed
    }
}
