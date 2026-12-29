use super::Engine;
use anyhow::{Result, ensure};
use solor_media_core::StreamInfo;
use windows::{
    Win32::{
        Media::MediaFoundation::{
            IMFMediaEngineEx, MF_MT_MAJOR_TYPE, MF_SD_LANGUAGE, MF_SD_STREAM_NAME,
            MFMediaType_Audio,
        },
        System::Com::StructuredStorage::PropVariantToGUID,
    },
    core::{BSTR, GUID, Interface},
};

fn audio_indices(engine: &IMFMediaEngineEx) -> Result<Vec<(u32, bool)>> {
    let mut audio = Vec::new();
    // SAFETY: Stream indices come from this engine. Each owned PROPVARIANT
    // stays alive through the conversion and is cleared on drop.
    unsafe {
        for index in 0..engine.GetNumberOfStreams()? {
            let kind = engine.GetStreamAttribute(index, &MF_MT_MAJOR_TYPE)?;
            if PropVariantToGUID(&kind)? == MFMediaType_Audio {
                audio.push((index, engine.GetStreamSelection(index)?.as_bool()));
            }
        }
    }
    Ok(audio)
}

impl Engine {
    pub fn audio_streams(&self) -> Result<Vec<StreamInfo>> {
        let engine = self.media.cast::<IMFMediaEngineEx>()?;
        let mut tracks = Vec::new();
        for (index, selected) in audio_indices(&engine)? {
            let text = |key: &GUID| {
                // SAFETY: The attribute and its key remain valid until copied.
                let value = unsafe { engine.GetStreamAttribute(index, key) }.ok()?;
                let value = BSTR::try_from(&value).ok()?;
                (!value.is_empty()).then(|| value.to_string())
            };
            tracks.push(StreamInfo {
                id: index.to_string(),
                title: text(&MF_SD_STREAM_NAME),
                language: text(&MF_SD_LANGUAGE),
                selected,
            });
        }
        Ok(tracks)
    }

    pub fn select_audio(&self, index: u32) -> Result<()> {
        let engine = self.media.cast::<IMFMediaEngineEx>()?;
        let tracks = audio_indices(&engine)?;
        ensure!(
            tracks.iter().any(|&(i, _)| i == index),
            "unknown audio stream"
        );
        if tracks.iter().all(|&(i, selected)| selected == (i == index)) {
            return Ok(());
        }
        // SAFETY: Only the audio indices of the current presentation are
        // staged, then applied together on the playback thread.
        unsafe {
            for (i, _) in tracks {
                engine.SetStreamSelection(i, i == index)?;
            }
            engine.ApplyStreamSelections()?;
        }
        Ok(())
    }
}
