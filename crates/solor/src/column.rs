use super::Pixels;
pub(crate) use super::layout::Margin;
use super::layout::{
    LayoutContext, LayoutError, LayoutNode, LayoutOutput, MeasureContext, Metrics, Origin, Query,
    Result, Size,
};
pub use solor_base::Edges;

fn add(a: Pixels, b: Pixels) -> Result<Pixels> {
    a.checked_add(b).ok_or(LayoutError::InvalidSize)
}

/// Margins on all four edges of a child's border box.
pub type Margins = Edges<Margin>;

pub(crate) fn has_auto_horizontal(margins: Margins) -> bool {
    margins.left == Margin::Auto || margins.right == Margin::Auto
}

pub(crate) fn horizontal_margin(margins: Margins) -> Result<Pixels> {
    add(margins.left.fixed_or_zero(), margins.right.fixed_or_zero())
}

pub(crate) fn width_inside_margins(margins: Margins, width: Pixels) -> Result<Pixels> {
    let width = width.saturating_sub(horizontal_margin(margins)?);
    if width.is_extent() {
        Ok(width)
    } else {
        Err(LayoutError::InvalidSize)
    }
}

fn left_offset(margins: Margins, available: Pixels, child: Pixels) -> Pixels {
    match margins.left {
        Margin::Fixed(value) => value,
        Margin::Auto => {
            let free = available.saturating_sub(child);
            if margins.right == Margin::Auto {
                free / 2.0
            } else {
                free
            }
        }
    }
}

/// Measures and stacks children from top to bottom in sibling order.
pub struct Column {
    /// Insets between the column bounds and its children.
    pub padding: Edges,
    /// Space between adjacent children in layout units.
    pub gap: Pixels,
}

impl Column {
    /// Creates a column with uniform padding and a gap between rows.
    pub const fn new(padding: Pixels, gap: Pixels) -> Self {
        Self {
            padding: Edges::all(padding),
            gap,
        }
    }

    fn child_query(&self, query: Query) -> Result<Query> {
        let inset = add(self.padding.left, self.padding.right)?;
        Ok(match query {
            Query::Natural => Query::Natural,
            Query::AtMost(width) => Query::AtMost(width.saturating_sub(inset)),
            Query::Exact(width) => Query::Exact(width.saturating_sub(inset)),
        })
    }

    /// A stretched child receives the width left after padding and fixed margins. Content bounds
    /// still describe the measured children and their reported overflow.
    pub fn layout_rows(
        &self,
        cx: &mut LayoutContext<'_, '_>,
        assigned: Size,
        stretch: Option<usize>,
    ) -> Result<LayoutOutput> {
        let inset = add(self.padding.left, self.padding.right)?;
        let inner_width = assigned.width.saturating_sub(inset);
        let query = Query::Exact(inner_width);
        let mut cursor = self.padding.top;
        let mut content = Size {
            width: inset,
            height: self.padding.top,
        };
        let mut baseline = None;
        for index in 0..cx.child_count() {
            if index > 0 {
                cursor = add(cursor, self.gap)?;
            }
            let (child, margin) = cx.measure_stack_item(index, query)?;
            let y = add(cursor, margin.top.fixed_or_zero())?;
            let end = add(y, child.size.height)?;
            let available = width_inside_margins(margin, inner_width)?;
            let mut size = child.size;
            if stretch == Some(index) {
                size.width = available;
            }
            let output = cx.layout_child(index, size)?;
            let x = add(
                self.padding.left,
                left_offset(margin, available, size.width),
            )?;
            cx.place_child(index, Origin { x, y })?;
            if index == 0 {
                baseline = output.baseline.map(|value| add(value, y)).transpose()?;
            }
            let right = add(child.size.width, margin.right.fixed_or_zero())?
                .max(child.size.width)
                .max(output.content.width);
            content.width = content.width.max(add(add(x, right)?, self.padding.right)?);
            content.height = content
                .height
                .max(add(y, child.size.height.max(output.content.height))?);
            cursor = add(end, margin.bottom.fixed_or_zero())?;
            content.height = content.height.max(cursor);
        }
        content.height = add(content.height, self.padding.bottom)?;
        Ok(LayoutOutput {
            baseline: baseline.filter(|b| b.is_extent() && *b <= content.height),
            content,
        })
    }
}

impl LayoutNode for Column {
    fn measure(&mut self, cx: &mut MeasureContext<'_, '_>, query: Query) -> Result<Metrics> {
        let child_query = self.child_query(query)?;
        let mut height = self.padding.top;
        let mut width = Pixels::default();
        let mut baseline = None;
        for index in 0..cx.child_count() {
            if index > 0 {
                height = add(height, self.gap)?;
            }
            let (child, margin) = cx.measure_stack_item(index, child_query)?;
            height = add(height, margin.top.fixed_or_zero())?;
            if index == 0 {
                baseline = child.baseline.map(|value| add(value, height)).transpose()?;
            }
            height = add(
                add(height, child.size.height)?,
                margin.bottom.fixed_or_zero(),
            )?;
            width = width.max(add(child.size.width, horizontal_margin(margin)?)?);
        }
        let height = add(height, self.padding.bottom)?.max(Pixels::default());
        Ok(Metrics {
            size: Size {
                width: query.resolve(add(width, add(self.padding.left, self.padding.right)?)?),
                height,
            },
            baseline: baseline.filter(|b| b.is_extent() && *b <= height),
        })
    }

    fn layout(&mut self, cx: &mut LayoutContext<'_, '_>, assigned: Size) -> Result<LayoutOutput> {
        self.layout_rows(cx, assigned, None)
    }
}
