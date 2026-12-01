use super::VideoPlayer;
use solor::{Context, Div, IntoElement, Render, Styled, div, layout::Origin, px, style::ObjectFit};

impl Render for VideoPlayer {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let frame = cx.signal(self.playback().frame);
        cx.spawn(move |cx| async move {
            let mut updates = self.subscribe();
            while let Some(playback) = updates.next().await {
                cx.set(frame, playback.frame)?;
            }
            Ok(())
        });
        div().w_full().h_full().paint(move |cx| {
            if let Some(image) = cx.read(frame)? {
                #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                let image = solor::ImageFill::from(image).with_live_presentation();
                cx.paint_image(Origin::default(), cx.size, image, ObjectFit::Contain)?;
            }
            Ok(())
        })
    }
}

/// Places video beneath application-owned children. Overlays share the container's
/// full bounds, including the letterbox area, and are clipped at its edges.
pub fn video_container(video: impl IntoElement) -> Div {
    div()
        .relative()
        .w_full()
        .h_full()
        .overflow_hidden()
        .child(div().absolute().inset(px(0.)).child(video))
}
