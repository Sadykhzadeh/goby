//! The user's own sound files, read through Media Foundation into mono float. Its DLLs are
//! loaded on first use: Windows' N editions come without them, and Goby must start there too.

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{HRESULT, HSTRING, Interface, PCSTR, PCWSTR, w};

/// A longer sound is cut here.
pub const MAX_SECONDS: usize = 15;

/// Whether a file of this name is worth listing as a sound.
pub fn is_sound(name: &str) -> bool {
    let end = name.rsplit_once('.').map_or("", |(_, e)| e);
    ["wav", "mp3", "m4a", "aac", "flac", "wma", "ogg"].iter().any(|e| end.eq_ignore_ascii_case(e))
}

type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type NewType = unsafe extern "system" fn(*mut *mut std::ffi::c_void) -> HRESULT;
type NewReader = unsafe extern "system" fn(PCWSTR, *mut std::ffi::c_void, *mut *mut std::ffi::c_void) -> HRESULT;

unsafe fn load(dll: PCWSTR, name: &std::ffi::CStr) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe {
        let module = LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        GetProcAddress(module, PCSTR(name.as_ptr().cast()))
    }
}

/// The sound in `path` as mono samples at `rate`, at most `MAX_SECONDS` of them. None for a
/// file Media Foundation cannot read.
pub fn decode(path: &str, rate: u32) -> Option<Vec<f32>> {
    const FIRST_AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    unsafe {
        // Already done on a thread that has it; either way COM is there afterwards.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let plat = w!("mfplat.dll");
        let startup: Startup = std::mem::transmute(load(plat, c"MFStartup")?);
        let new_type: NewType = std::mem::transmute(load(plat, c"MFCreateMediaType")?);
        let new_reader: NewReader = std::mem::transmute(load(w!("mfreadwrite.dll"), c"MFCreateSourceReaderFromURL")?);
        // MFSTARTUP_LITE; never shut down, as the next sound needs it again.
        startup(MF_VERSION, 1).ok().ok()?;

        let mut raw = std::ptr::null_mut();
        new_reader(PCWSTR(HSTRING::from(path).as_ptr()), std::ptr::null_mut(), &mut raw).ok().ok()?;
        let reader = IMFSourceReader::from_raw(raw);
        let mut raw = std::ptr::null_mut();
        new_type(&mut raw).ok().ok()?;
        let want = IMFMediaType::from_raw(raw);
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok()?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float).ok()?;
        want.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1).ok()?;
        want.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate).ok()?;
        want.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32).ok()?;
        want.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4).ok()?;
        want.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * 4).ok()?;
        reader.SetCurrentMediaType(FIRST_AUDIO, None, &want).ok()?;

        let most = MAX_SECONDS * rate as usize;
        let mut out = Vec::new();
        while out.len() < most {
            let (mut flags, mut sample) = (0u32, None);
            reader.ReadSample(FIRST_AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample)).ok()?;
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer().ok()?;
                let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
                buffer.Lock(&mut data, None, Some(&mut len)).ok()?;
                let bytes = std::slice::from_raw_parts(data, len as usize);
                // A float file can hold anything; one NaN would spoil the whole mix.
                out.extend(bytes.as_chunks::<4>().0.iter().map(|&b| {
                    let x = f32::from_le_bytes(b);
                    if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 }
                }));
                buffer.Unlock().ok()?;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        out.truncate(most);
        (!out.is_empty()).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stereo 16-bit WAV file at 24 kHz, both channels holding `value`.
    fn wav(frames: usize, value: i16) -> Vec<u8> {
        let data = frames as u32 * 4;
        let mut out = Vec::new();
        out.extend(b"RIFF");
        out.extend((36 + data).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(24_000u32.to_le_bytes());
        out.extend(96_000u32.to_le_bytes());
        out.extend(4u16.to_le_bytes());
        out.extend(16u16.to_le_bytes());
        out.extend(b"data");
        out.extend(data.to_le_bytes());
        out.extend((0..frames * 2).flat_map(|_| value.to_le_bytes()));
        out
    }

    fn decoded(name: &str, bytes: &[u8]) -> Option<Vec<f32>> {
        let temp = crate::files::temp_dir().unwrap();
        let path = format!("{temp}goby-decode-{}-{name}", std::process::id());
        assert!(crate::files::write(&path, bytes));
        let out = decode(&path, 48_000);
        crate::files::remove_file(&path);
        out
    }

    #[test]
    fn a_file_comes_out_mono_at_the_asked_rate_and_no_longer_than_the_limit() {
        let out = decoded("short.wav", &wav(24_000, 16_384)).expect("a second of sound");
        assert!((out.len() as i64 - 48_000).abs() < 500, "{}", out.len());
        assert!((out[24_000] - 0.5).abs() < 0.02, "{}", out[24_000]);
        let long = decoded("long.wav", &wav(24_000 * 17, 1000)).expect("sound");
        assert_eq!(long.len(), MAX_SECONDS * 48_000);
    }

    #[test]
    fn a_file_that_is_no_sound_gives_nothing() {
        assert_eq!(decoded("junk.mp3", b"not a sound at all"), None);
        assert_eq!(decode("C:\\no\\such\\file.wav", 48_000), None);
    }

    #[test]
    fn sounds_are_told_by_their_endings() {
        assert!(is_sound("Bruh.MP3") && is_sound("a.b.wav"));
        assert!(!is_sound("desktop.ini") && !is_sound("wav"));
    }
}
