//! Render isolated SVG groups in the coordinate system of the requested pixels.
use resvg::tiny_skia::{
    FillRule, FilterQuality, Mask, Paint, Pattern, Pixmap, Rect, SpreadMode, Transform,
};
use usvg::{Group, Node};

pub(super) fn render(tree: &usvg::Tree, transform: Transform, target: &mut Pixmap) {
    let nodes = tree.root().children();
    let first = draw_covering_gradient(tree, transform, target);
    if children(&nodes[first..], transform, target).is_none() {
        target.data_mut().fill(0);
        resvg::render(tree, transform, &mut target.as_mut());
    }
}

// Probe the topmost likely cover on the empty destination. A coarse mask only
// rules out candidates. Even a single partially covered pixel needs the layers below.
fn draw_covering_gradient(tree: &usvg::Tree, transform: Transform, target: &mut Pixmap) -> usize {
    if tree.linear_gradients().is_empty() && tree.radial_gradients().is_empty() {
        return 0;
    }
    let width = target.width() as f32;
    let height = target.height() as f32;
    for (index, node) in tree.root().children().iter().enumerate().skip(1).rev() {
        let Node::Path(path) = node else { continue };
        let Some(fill) = path.fill() else { continue };
        let stops = match fill.paint() {
            usvg::Paint::LinearGradient(g) => g.stops(),
            usvg::Paint::RadialGradient(g) => g.stops(),
            _ => continue,
        };
        if !path.is_visible() || path.stroke().is_some() || fill.opacity().get() != 1. {
            continue;
        }
        let Some(bounds) = path.bounding_box().transform(transform) else {
            continue;
        };
        if bounds.left() > 0.
            || bounds.top() > 0.
            || bounds.right() < width
            || bounds.bottom() < height
            || stops.iter().any(|stop| stop.opacity().get() != 1.)
        {
            continue;
        }
        let Some(mut mask) = Mask::new(8, 8) else {
            break;
        };
        mask.fill_path(
            path.data(),
            fill_rule(fill),
            true,
            transform.post_scale(8. / width, 8. / height),
        );
        if !uniform(mask.data(), 255) {
            continue;
        }
        if draw_node(node, transform, target).is_some()
            && target
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .fold(255, |a, pixel| a & pixel[3])
                == 255
        {
            return index + 1;
        }
        target.data_mut().fill(0);
        break;
    }
    0
}

// Each isolated group is clipped in its parent's coordinates before rebasing the children.
// Reusing a root-relative limit in a nested layer can discard visible descendants.
fn children(nodes: &[Node], transform: Transform, target: &mut Pixmap) -> Option<()> {
    let extent = Rect::from_xywh(0., 0., target.width() as f32, target.height() as f32)?;
    let visible = extent.outset(2., 2.)?;
    for node in nodes {
        if let Node::Group(group) = node {
            let local = transform.pre_concat(group.transform());
            let bounds = group.layer_bounding_box().transform(local)?.to_rect();
            let Some(bounds) = bounds.intersect(&visible) else {
                continue;
            };
            if group.should_isolate() {
                if group.blend_mode() != usvg::BlendMode::Normal {
                    return None;
                }
                if let Some(area) = bounds.outset(2., 2.)?.intersect(&extent) {
                    composite(group, local, area, target)?;
                }
            } else {
                children(group.children(), local, target)?;
            }
        } else if node
            .stroke_bounding_box()
            .transform(transform)?
            .intersect(&visible)
            .is_some()
        {
            draw_node(node, transform, target)?;
        }
    }
    Some(())
}

fn draw_node(node: &Node, transform: Transform, target: &mut Pixmap) -> Option<()> {
    // render_node moves the absolute layer bounds to the origin before drawing.
    if let Some(bounds) = node.abs_layer_bounding_box() {
        return resvg::render_node(
            node,
            transform.pre_translate(bounds.x(), bounds.y()),
            &mut target.as_mut(),
        );
    }
    // Axis-aligned lines can have a visible stroke without fill bounds.
    if let Node::Path(path) = node
        && path.is_visible()
        && let Some(stroke) = path.stroke()
    {
        let usvg::Paint::Color(color) = stroke.paint() else {
            return None;
        };
        let mut paint = Paint {
            anti_alias: path.rendering_mode().use_shape_antialiasing(),
            ..Default::default()
        };
        paint.set_color_rgba8(color.red, color.green, color.blue, stroke.opacity().to_u8());
        target.stroke_path(path.data(), &paint, &stroke.to_tiny_skia(), transform, None);
    }
    Some(())
}

fn composite(group: &Group, transform: Transform, area: Rect, target: &mut Pixmap) -> Option<()> {
    let rect = area.round_out()?;
    let transform = transform.post_translate(-rect.x() as f32, -rect.y() as f32);
    let mut layer = Pixmap::new(rect.width(), rect.height())?;
    children(group.children(), transform, &mut layer)?;
    let Some(bounds) = painted_bounds(&layer, rect.x(), rect.y()) else {
        return Some(());
    };
    if let Some(clip) = group.clip_path() {
        if clip.clip_path().is_some() {
            return None;
        }
        let mut mask = Mask::new(rect.width(), rect.height())?;
        clip_paths(
            clip.root(),
            transform.pre_concat(clip.transform()),
            &mut mask,
        )?;
        if !uniform(mask.data(), 255) {
            layer.apply_mask(&mask);
        }
    }
    let shader = Pattern::new(
        layer.as_ref(),
        SpreadMode::Pad,
        FilterQuality::Nearest,
        group.opacity().get(),
        Transform::from_translate(rect.x() as f32, rect.y() as f32),
    );
    target.fill_rect(
        bounds,
        &Paint {
            shader,
            anti_alias: false,
            ..Default::default()
        },
        Transform::identity(),
        None,
    );
    Some(())
}

// A group can span the viewport while only a sliver of one contour is visible.
// Trim whole transparent blocks so finding horizontal bounds costs less than compositing.
fn painted_bounds(layer: &Pixmap, x: i32, y: i32) -> Option<Rect> {
    const BLOCK: usize = 128;
    let transparent = |&block: &&[u8; BLOCK]| block == &[0; BLOCK];
    let stride = layer.width() as usize * 4;
    let rows = layer.data().chunks_exact(stride);
    let top = rows.clone().position(|row| !uniform(row, 0))?;
    let bottom = rows.clone().rposition(|row| !uniform(row, 0))? + 1;
    let (mut left, mut right) = (stride, stride);
    for row in rows.take(bottom).skip(top) {
        let (prefix, _) = row[..left].as_chunks::<BLOCK>();
        let (_, suffix) = row[stride - right..].as_rchunks::<BLOCK>();
        left = prefix.iter().take_while(transparent).count() * BLOCK;
        right = suffix.iter().rev().take_while(transparent).count() * BLOCK;
        if left == 0 && right == 0 {
            break;
        }
    }
    Rect::from_xywh(
        x as f32 + (left / 4) as f32,
        y as f32 + top as f32,
        ((stride - left - right) / 4) as f32,
        (bottom - top) as f32,
    )
}

fn uniform(bytes: &[u8], value: u8) -> bool {
    let (blocks, tail) = bytes.as_chunks::<128>();
    blocks.iter().all(|block| block == &[value; 128]) && tail.iter().all(|&b| b == value)
}

fn fill_rule(fill: &usvg::Fill) -> FillRule {
    match fill.rule() {
        usvg::FillRule::EvenOdd => FillRule::EvenOdd,
        usvg::FillRule::NonZero => FillRule::Winding,
    }
}

fn clip_paths(parent: &Group, transform: Transform, mask: &mut Mask) -> Option<()> {
    for node in parent.children() {
        match node {
            Node::Path(path) => {
                if !path.is_visible() {
                    continue;
                }
                mask.fill_path(
                    path.data(),
                    fill_rule(path.fill()?),
                    path.rendering_mode().use_shape_antialiasing(),
                    transform,
                );
            }
            Node::Group(group) if group.clip_path().is_none() => {
                clip_paths(group, transform.pre_concat(group.transform()), mask)?
            }
            _ => return None,
        }
    }
    Some(())
}
