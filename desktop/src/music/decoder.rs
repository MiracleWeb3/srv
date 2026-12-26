//! Panic-proof pure-Rust Symphonia audio decoder implementing `rodio::Source<Item = f32>`.
//!
//! Why this exists instead of `rodio::Decoder::new`:
//! - `rodio 0.20.1`'s internal `ReadSeekSource` hardcodes `MediaSource::byte_len() -> None` and
//!   panics with `unreachable!("Seek errors should not occur during initialization")` on fragmented
//!   MP4 (`ftypiso5` / `moof`+`mdat` — used by YouTube DASH `m4a` and SoundCloud `aac_160k` HLS),
//!   killing the audio playback thread permanently and freezing the UI on `Buffering…`.
//! - Passing `std::fs::File` directly to `MediaSourceStream` exposes the exact `byte_len()`,
//!   decodes fMP4 / DASH M4A / AAC / MP3 / FLAC / Ogg Vorbis / WAV directly to `f32` (zero `i16`
//!   quantization loss), supports coarse seeking cleanly, and never panics.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use rodio::source::SeekError;
use rodio::Source;
use symphonia::core::audio::{SampleBuffer, SignalSpec};
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

use super::stream::LiveStreamReader;

const MAX_CONSECUTIVE_DECODE_ERRORS: usize = 8;

/// Adapter exposing `LiveStreamReader` as a non-seekable `symphonia::core::io::MediaSource`
/// (with probe-prefix seeking during format detection handled safely).
struct LiveMediaSource {
    inner: LiveStreamReader,
}

impl MediaSource for LiveMediaSource {
    fn is_seekable(&self) -> bool {
        false
    }

    fn byte_len(&self) -> Option<u64> {
        None
    }
}

impl Read for LiveMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Seek for LiveMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

/// Pure-Rust Symphonia `f32` audio source supporting fMP4/DASH M4A, AAC, MP3, FLAC, Ogg, WAV.
pub struct SymphoniaAudioSource {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    spec: SignalSpec,
    samples: Vec<f32>,
    sample_pos: usize,
    total_duration: Option<Duration>,
    seekable: bool,
}

impl SymphoniaAudioSource {
    /// Opens a local or cached audio file with real `File::metadata().len()` (`byte_len() = Some`).
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("open audio: {e}"))?;
        let ext = path.extension().and_then(|e| e.to_str());
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        Self::from_mss(mss, ext, true)
    }

    /// Opens an infinite Icecast / HTTP live radio stream.
    pub fn from_live_stream(reader: LiveStreamReader, ext_hint: Option<&str>) -> Result<Self, String> {
        let mss = MediaSourceStream::new(Box::new(LiveMediaSource { inner: reader }), Default::default());
        Self::from_mss(mss, ext_hint, false)
    }

    fn from_mss(
        mss: MediaSourceStream,
        ext_hint: Option<&str>,
        seekable: bool,
    ) -> Result<Self, String> {
        let mut hint = Hint::new();
        if let Some(ext) = ext_hint.filter(|e| !e.is_empty()) {
            hint.with_extension(ext);
        }
        let format_opts = FormatOptions {
            enable_gapless: true,
            ..Default::default()
        };
        let metadata_opts = MetadataOptions::default();
        let mut probed = symphonia::default::get_probe()
            .format(&hint, mss, &format_opts, &metadata_opts)
            .map_err(|e| format!("probe audio failed: {e}"))?;

        let track = probed
            .format
            .default_track()
            .filter(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .or_else(|| {
                probed
                    .format
                    .tracks()
                    .iter()
                    .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            })
            .ok_or_else(|| "no supported audio track found".to_string())?;

        let track_id = track.id;
        let total_duration = track
            .codec_params
            .time_base
            .zip(track.codec_params.n_frames)
            .and_then(|(tb, frames)| {
                if frames == 0 {
                    return None;
                }
                let t = tb.calc_time(frames);
                let secs = t.seconds as f64 + t.frac;
                (secs > 0.05).then(|| Duration::from_secs_f64(secs))
            });

        let mut decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| format!("unsupported audio codec: {e}"))?;

        // Decode the very first audio packet immediately so `spec` (channels + sample_rate)
        // is guaranteed accurate even for fMP4/AAC streams where `codec_params.channels` is None.
        let mut decode_errors = 0usize;
        let (spec, samples) = loop {
            let pkt = match probed.format.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(e)) if e.kind() == io::ErrorKind::UnexpectedEof => {
                    return Err("audio stream ended before first frame".into());
                }
                Err(e) => return Err(format!("read first audio packet failed: {e}")),
            };
            if pkt.track_id() != track_id {
                continue;
            }
            match decoder.decode(&pkt) {
                Ok(audio_buf) => {
                    if audio_buf.frames() == 0 {
                        continue;
                    }
                    let spec = *audio_buf.spec();
                    let mut sb = SampleBuffer::<f32>::new(audio_buf.capacity() as u64, spec);
                    sb.copy_interleaved_ref(audio_buf);
                    break (spec, sb.samples().to_vec());
                }
                Err(SymError::DecodeError(_)) if decode_errors < MAX_CONSECUTIVE_DECODE_ERRORS => {
                    decode_errors += 1;
                    continue;
                }
                Err(SymError::ResetRequired) => {
                    decoder.reset();
                    continue;
                }
                Err(e) => return Err(format!("decode first audio frame failed: {e}")),
            }
        };

        Ok(Self {
            format: probed.format,
            decoder,
            track_id,
            spec,
            samples,
            sample_pos: 0,
            total_duration,
            seekable,
        })
    }

    fn refill_samples(&mut self) -> bool {
        self.samples.clear();
        self.sample_pos = 0;
        let mut decode_errors = 0usize;

        loop {
            let pkt = match self.format.next_packet() {
                Ok(p) => p,
                Err(_) => return false,
            };
            if pkt.track_id() != self.track_id {
                continue;
            }
            match self.decoder.decode(&pkt) {
                Ok(audio_buf) => {
                    if audio_buf.frames() == 0 {
                        continue;
                    }
                    let spec = *audio_buf.spec();
                    self.spec = spec;
                    let mut sb = SampleBuffer::<f32>::new(audio_buf.capacity() as u64, spec);
                    sb.copy_interleaved_ref(audio_buf);
                    self.samples.extend_from_slice(sb.samples());
                    return !self.samples.is_empty();
                }
                Err(SymError::DecodeError(_)) if decode_errors < MAX_CONSECUTIVE_DECODE_ERRORS => {
                    decode_errors += 1;
                    continue;
                }
                Err(SymError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(_) => return false,
            }
        }
    }
}

impl Iterator for SymphoniaAudioSource {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.sample_pos >= self.samples.len() && !self.refill_samples() {
            return None;
        }
        let s = self.samples[self.sample_pos];
        self.sample_pos += 1;
        Some(s)
    }
}

impl Source for SymphoniaAudioSource {
    fn current_frame_len(&self) -> Option<usize> {
        let rem = self.samples.len().saturating_sub(self.sample_pos);
        if rem > 0 {
            Some(rem)
        } else {
            None
        }
    }

    fn channels(&self) -> u16 {
        self.spec.channels.count().max(1) as u16
    }

    fn sample_rate(&self) -> u32 {
        self.spec.rate.max(8_000)
    }

    fn total_duration(&self) -> Option<Duration> {
        self.total_duration
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        if !self.seekable {
            return Err(SeekError::NotSupported {
                underlying_source: "SymphoniaAudioSource(live)",
            });
        }
        let target = Time::new(pos.as_secs(), pos.subsec_nanos() as f64 / 1_000_000_000.0);
        match self.format.seek(
            SeekMode::Coarse,
            SeekTo::Time {
                time: target,
                track_id: Some(self.track_id),
            },
        ) {
            Ok(_) => {
                self.decoder.reset();
                self.samples.clear();
                self.sample_pos = 0;
                Ok(())
            }
            Err(_) => Err(SeekError::NotSupported {
                underlying_source: "SymphoniaAudioSource",
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symphonia_source_decodes_and_seeks_cleanly() {
        let dir = std::env::temp_dir().join(format!("srv-dec-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let wav_path = dir.join("tone.wav");

        let sr: u32 = 44_100;
        let ch: u16 = 2;
        let frames = sr * 2;
        let data_bytes = frames * (ch as u32) * 2;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&ch.to_le_bytes());
        wav.extend_from_slice(&sr.to_le_bytes());
        wav.extend_from_slice(&(sr * ch as u32 * 2).to_le_bytes());
        wav.extend_from_slice(&(ch * 2).to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..frames {
            let v = (((i * 200) % 20_000) as i16).to_le_bytes();
            wav.extend_from_slice(&v);
            wav.extend_from_slice(&v);
        }
        std::fs::write(&wav_path, &wav).unwrap();

        let mut src = SymphoniaAudioSource::from_file(&wav_path).expect("decode wav");
        assert_eq!(src.channels(), 2);
        assert_eq!(src.sample_rate(), 44_100);
        let first_10k: Vec<f32> = src.by_ref().take(10_000).collect();
        assert_eq!(first_10k.len(), 10_000);
        assert!(first_10k.iter().any(|s| s.abs() > 0.05));
        assert!(src.try_seek(Duration::from_millis(900)).is_ok());
        assert_eq!(src.by_ref().take(1_000).count(), 1_000);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
