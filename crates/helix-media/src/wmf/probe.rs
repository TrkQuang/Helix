//! Real Windows Media Foundation (`MFTEnumEx`) codec capability probe.

use windows::Win32::Media::MediaFoundation::{
    MFAudioFormat_AAC, MFAudioFormat_MP3, MFAudioFormat_Opus, MFAudioFormat_PCM,
    MFAudioFormat_Vorbis, MFTEnumEx, MFVideoFormat_AV1, MFVideoFormat_H264, MFVideoFormat_VP80,
    MFVideoFormat_VP90, MFT_CATEGORY_AUDIO_DECODER, MFT_CATEGORY_VIDEO_DECODER,
    MFT_ENUM_FLAG_ASYNCMFT, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER,
    MFT_ENUM_FLAG_SYNCMFT, MFT_REGISTER_TYPE_INFO,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows_core::GUID;

use crate::codec::{CodecCapability, CodecSupportLevel, MediaCapabilities};
use crate::wmf::MfGuard;

/// Enumerates real installed WMF video/audio decoder transforms on this Windows host.
pub fn probe_host_codecs(sandboxed_probe: bool) -> MediaCapabilities {
    let Ok(_mf) = MfGuard::new() else {
        return MediaCapabilities {
            sandboxed_probe,
            codecs: Vec::new(),
        };
    };

    let video_specs: [(&str, GUID, &str); 4] = [
        ("h264", MFVideoFormat_H264, "H.264 / AVC"),
        ("vp8", MFVideoFormat_VP80, "VP8"),
        ("vp9", MFVideoFormat_VP90, "VP9"),
        ("av1", MFVideoFormat_AV1, "AV1"),
    ];
    let audio_specs: [(&str, GUID, &str); 5] = [
        ("aac", MFAudioFormat_AAC, "AAC"),
        ("mp3", MFAudioFormat_MP3, "MP3"),
        ("pcm", MFAudioFormat_PCM, "PCM / WAV"),
        ("opus", MFAudioFormat_Opus, "Opus"),
        ("vorbis", MFAudioFormat_Vorbis, "Vorbis"),
    ];

    let mut codecs = Vec::with_capacity(11);
    let mut has_h264 = false;
    let mut has_aac = false;
    let mut has_vp9_or_vp8 = false;

    for (key, subtype, label) in video_specs {
        let cap = enum_mft_decoder(key, label, MFT_CATEGORY_VIDEO_DECODER, subtype);
        if key == "h264" && cap.support != CodecSupportLevel::Unsupported {
            has_h264 = true;
        }
        if (key == "vp9" || key == "vp8") && cap.support != CodecSupportLevel::Unsupported {
            has_vp9_or_vp8 = true;
        }
        codecs.push(cap);
    }

    for (key, subtype, label) in audio_specs {
        let cap = if key == "pcm" {
            // Uncompressed RIFF PCM requires no compressed decoder MFT; parsed natively.
            CodecCapability {
                name: String::from("pcm"),
                support: CodecSupportLevel::Probably,
                hardware_accelerated: false,
                detail: String::from("Native PCM/WAV parser + WASAPI"),
            }
        } else {
            enum_mft_decoder(key, label, MFT_CATEGORY_AUDIO_DECODER, subtype)
        };
        if key == "aac" && cap.support != CodecSupportLevel::Unsupported {
            has_aac = true;
        }
        codecs.push(cap);
    }

    codecs.push(CodecCapability {
        name: String::from("mp4"),
        support: if has_h264 || has_aac {
            CodecSupportLevel::Probably
        } else {
            CodecSupportLevel::Unsupported
        },
        hardware_accelerated: false,
        detail: String::from("WMF MPEG-4 byte stream handler (IMFSourceReader)"),
    });
    codecs.push(CodecCapability {
        name: String::from("webm"),
        support: if has_vp9_or_vp8 {
            CodecSupportLevel::Maybe
        } else {
            CodecSupportLevel::Unsupported
        },
        hardware_accelerated: false,
        detail: if has_vp9_or_vp8 {
            String::from("Requires OS WebMediaExtensions/VP9 byte-stream verification")
        } else {
            String::from("No WebM/VPx decoder MFT installed")
        },
    });

    MediaCapabilities {
        sandboxed_probe,
        codecs,
    }
}

fn enum_mft_decoder(key: &str, label: &str, category: GUID, subtype: GUID) -> CodecCapability {
    let major = if category == MFT_CATEGORY_VIDEO_DECODER {
        windows::Win32::Media::MediaFoundation::MFMediaType_Video
    } else {
        windows::Win32::Media::MediaFoundation::MFMediaType_Audio
    };
    let in_type = MFT_REGISTER_TYPE_INFO {
        guidMajorType: major,
        guidSubtype: subtype,
    };

    let hw_count = count_mfts(
        category,
        MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
        &in_type,
    );
    let sw_count = count_mfts(
        category,
        MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
        &in_type,
    );

    if hw_count > 0 {
        CodecCapability {
            name: key.to_owned(),
            support: CodecSupportLevel::Probably,
            hardware_accelerated: true,
            detail: format!("{label}: {hw_count} HW MFT, {sw_count} SW MFT"),
        }
    } else if sw_count > 0 {
        CodecCapability {
            name: key.to_owned(),
            support: CodecSupportLevel::Probably,
            hardware_accelerated: false,
            detail: format!("{label}: {sw_count} SW MFT (no HW MFT)"),
        }
    } else {
        CodecCapability {
            name: key.to_owned(),
            support: CodecSupportLevel::Unsupported,
            hardware_accelerated: false,
            detail: format!("{label}: no MFT registered on host"),
        }
    }
}

fn count_mfts(
    category: GUID,
    flags: windows::Win32::Media::MediaFoundation::MFT_ENUM_FLAG,
    in_type: &MFT_REGISTER_TYPE_INFO,
) -> u32 {
    let mut activate_ptrs = std::ptr::null_mut();
    let mut count: u32 = 0;
    // SAFETY: `in_type` points to a valid stack struct; returned COM array is released
    // element-by-element via Drop (`from_raw` / `Release`) and freed via `CoTaskMemFree`.
    #[allow(unsafe_code)]
    let res = unsafe {
        MFTEnumEx(
            category,
            flags,
            Some(in_type),
            None,
            &raw mut activate_ptrs,
            &raw mut count,
        )
    };
    if res.is_err() {
        return 0;
    }
    if !activate_ptrs.is_null() {
        // SAFETY: `MFTEnumEx` allocated `count` COM pointers using CoTaskMemAlloc.
        #[allow(unsafe_code)]
        unsafe {
            let slice = std::slice::from_raw_parts_mut(activate_ptrs, count as usize);
            for slot in slice.iter_mut() {
                drop(slot.take());
            }
            CoTaskMemFree(Some(activate_ptrs.cast()));
        }
    }
    count
}
