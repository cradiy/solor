use super::*;
use crate::{layer_shell::LayerSurfaceHandle, wayland::application::fixture::Host};
use solor::{
    platform::{BackdropMaterial, BackdropRegion, SurfaceRect},
    px,
};

#[test]
fn capsule_snapshots_survive_capability_changes_and_clear() -> anyhow::Result<()> {
    let mut host = Host::with_globals(
        &[],
        &[
            ("afar_backdrop_manager_v1", 1),
            ("ext_background_effect_manager_v1", 1),
        ],
    )?;
    host.peer.set_nonblocking(true)?;
    let qh = host.queue_handle();
    let compositor = host.desktop().compositor_handle.clone().unwrap();
    let content = compositor.create_surface(&qh, ());
    let mut managers = std::mem::take(&mut host.desktop().effects);
    let manager = managers.optical.as_ref().unwrap().1.id().protocol_id();
    managers.standard_blur = true;
    let size = Size {
        width: px(124.),
        height: px(24.),
    };
    let left = BackdropRegion::new(
        SurfaceRect::new(px(0.5), px(0.), px(60.), px(24.)),
        BackdropMaterial {
            blur_radius: px(12.),
            bevel_width: px(8.),
            refraction: px(-4.),
            ..Default::default()
        },
    )
    .rounded(px(12.));
    let mut right = left;
    right.bounds.origin.x = px(64.);
    right.material.refraction = px(0.);
    right.fallback = BackdropFallback::None;

    let panel = LayerSurfaceHandle::new(true)?;
    panel.set_backdrop_regions(&[left, right])?;
    let mut invalid = left;
    invalid.bounds.size.height = px(0.001);
    assert!(panel.set_backdrop_regions(&[invalid]).is_err());
    assert!(panel.set_backdrop_regions(&[left; 33]).is_err());
    let binding = panel.claim()?;
    let mut state = SurfaceBackdrop {
        request: binding.take().backdrop.unwrap(),
        controller: None,
        dirty: true,
    };
    host.connection().flush()?;
    host.drain_wire_packets();
    let mut apply = |state: &mut SurfaceBackdrop, flags| -> anyhow::Result<_> {
        managers.flags = flags;
        if state.apply(&managers, &compositor, &content, size, &qh) {
            content.commit();
        }
        host.connection().flush()?;
        Ok(host.drain_wire_packets())
    };
    let all = afar::Capability::all();
    let packets = apply(&mut state, all)?;
    let word = |data: &[u8]| i32::from_ne_bytes(data[..4].try_into().unwrap());
    let object = |id, opcode| {
        let (_, _, payload) = packets
            .iter()
            .find(|(sender, op, _)| (*sender, *op) == (id, opcode))
            .unwrap();
        word(payload) as u32
    };
    let surface = object(manager, 0);
    let descriptor = object(manager, 1);
    let mut strength = 0;
    let mut snapshots = Vec::new();
    for (id, op, data) in packets {
        if id == descriptor && op == 4 {
            strength = word(&data[4..]);
        } else if id == surface && op == 1 {
            snapshots.push(strength);
        }
    }
    assert_eq!(snapshots, [-4 * 256, 0]);
    assert!(apply(&mut state, all)?.is_empty());

    let packets = apply(&mut state, afar::Capability::empty())?;
    let mask = packets
        .iter()
        .find(|(id, op, _)| *id == compositor.id().protocol_id() && *op == 1)
        .unwrap();
    let strips: Vec<_> = packets
        .iter()
        .filter(|(id, op, _)| *id == word(&mask.2) as u32 && *op == 1)
        .map(|(_, _, data)| data)
        .collect();
    assert!(strips.len() > 1);
    assert!(strips.iter().all(|row| word(row) + word(&row[8..]) <= 61));
    assert_eq!(strips.iter().map(|row| word(&row[12..])).sum::<i32>(), 24);

    let restored = apply(&mut state, all)?;
    let restored_surface = restored
        .iter()
        .find(|(id, op, _)| *id == manager && *op == 0)
        .unwrap();
    panel.set_backdrop_regions(&[])?;
    state.request = binding.take().backdrop.unwrap();
    let cleared = apply(&mut state, all)?;
    assert!(
        cleared
            .iter()
            .any(|(id, op, _)| *id == word(&restored_surface.2) as u32 && *op == 2)
    );
    Ok(())
}
