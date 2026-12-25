//! Honest codec capability representation and HTML `canPlayType()` MIME parser.

use crate::error::MediaError;

/// Honest support status for a codec or container on the current host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CodecSupportLevel {
    /// Not available on this host.
    Unsupported = 0,
    /// Present only via software decoder or optional OS extension.
    Maybe = 1,
    /// Verified available with native OS decoder.
    Probably = 2,
}

impl CodecSupportLevel {
    /// Decodes a validated byte into [`CodecSupportLevel`].
    pub fn from_u8(v: u8) -> Result<Self, MediaError> {
        match v {
            0 => Ok(Self::Unsupported),
            1 => Ok(Self::Maybe),
            2 => Ok(Self::Probably),
            other => Err(MediaError::InvalidMessage(format!(
                "invalid codec support byte {other}"
            ))),
        }
    }

    /// Maps to HTMLMediaElement `canPlayType()` return value (`""`, `"maybe"`, `"probably"`).
    pub const fn as_html_str(self) -> &'static str {
        match self {
            Self::Unsupported => "",
            Self::Maybe => "maybe",
            Self::Probably => "probably",
        }
    }
}

/// Probed capability record for one codec/container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecCapability {
    /// Canonical lowercase codec key (e.g. `"h264"`, `"aac"`, `"vp9"`, `"av1"`, `"mp3"`, `"pcm"`).
    pub name: String,
    /// Honest availability level.
    pub support: CodecSupportLevel,
    /// True if a hardware MFT decoder was enumerated.
    pub hardware_accelerated: bool,
    /// Human-readable OS transform name or missing-extension note.
    pub detail: String,
}

/// Full capability snapshot returned by the Media Utility Process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaCapabilities {
    /// True if the probe executed inside a hardened utility process.
    pub sandboxed_probe: bool,
    /// Per-codec results.
    pub codecs: Vec<CodecCapability>,
}

impl MediaCapabilities {
    /// Returns the probed support level for a canonical codec name.
    pub fn support_for(&self, codec_key: &str) -> CodecSupportLevel {
        self.codecs
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(codec_key))
            .map_or(CodecSupportLevel::Unsupported, |c| c.support)
    }

    /// Evaluates an HTML `canPlayType(mime)` string strictly from probed capabilities.
    ///
    /// Never reports `"probably"` for codecs that are absent or unverified on this host.
    pub fn can_play_type(&self, mime_raw: &str) -> CodecSupportLevel {
        let lower = mime_raw.trim().to_ascii_lowercase();
        let (essence, codecs) = parse_mime_and_codecs(&lower);

        let container_level = match essence {
            "video/mp4" | "audio/mp4" | "audio/x-m4a" => self.support_for("mp4"),
            "audio/mpeg" | "audio/mp3" => {
                return self.support_for("mp3");
            }
            "audio/wav" | "audio/wave" | "audio/x-wav" => {
                return self.support_for("pcm");
            }
            "video/webm" | "audio/webm" => self.support_for("webm"),
            "audio/ogg" | "application/ogg" => {
                let opus = self.support_for("opus");
                let vorbis = self.support_for("vorbis");
                if opus == CodecSupportLevel::Unsupported
                    && vorbis == CodecSupportLevel::Unsupported
                {
                    CodecSupportLevel::Unsupported
                } else {
                    // Ogg container decode is only partially verified end-to-end; never over-claim.
                    CodecSupportLevel::Maybe
                }
            }
            _ => return CodecSupportLevel::Unsupported,
        };

        if container_level == CodecSupportLevel::Unsupported {
            return CodecSupportLevel::Unsupported;
        }

        if codecs.is_empty() {
            return match essence {
                "video/mp4" => {
                    if self.support_for("h264") != CodecSupportLevel::Unsupported {
                        CodecSupportLevel::Maybe
                    } else {
                        CodecSupportLevel::Unsupported
                    }
                }
                "audio/mp4" | "audio/x-m4a" => {
                    if self.support_for("aac") != CodecSupportLevel::Unsupported {
                        CodecSupportLevel::Maybe
                    } else {
                        CodecSupportLevel::Unsupported
                    }
                }
                "video/webm" | "audio/webm" | "audio/ogg" | "application/ogg" => {
                    CodecSupportLevel::Maybe
                }
                _ => CodecSupportLevel::Unsupported,
            };
        }

        let mut all_probably = container_level == CodecSupportLevel::Probably;
        for c in &codecs {
            let key = normalize_codec_token(c);
            let Some(k) = key else {
                return CodecSupportLevel::Unsupported;
            };
            match self.support_for(k) {
                CodecSupportLevel::Unsupported => return CodecSupportLevel::Unsupported,
                CodecSupportLevel::Maybe => all_probably = false,
                CodecSupportLevel::Probably => {}
            }
        }
        if all_probably {
            CodecSupportLevel::Probably
        } else {
            CodecSupportLevel::Maybe
        }
    }
}

fn parse_mime_and_codecs(lower: &str) -> (&str, Vec<&str>) {
    let mut parts = lower.split(';');
    let essence = parts.next().map_or("", str::trim);
    let mut codecs = Vec::new();
    for p in parts {
        let p = p.trim();
        if let Some(rest) = p.strip_prefix("codecs=") {
            let unquoted = rest.trim().trim_matches('"').trim_matches('\'');
            for c in unquoted.split(',') {
                let c = c.trim();
                if !c.is_empty() {
                    codecs.push(c);
                }
            }
        }
    }
    (essence, codecs)
}

fn normalize_codec_token(token: &str) -> Option<&'static str> {
    if token.starts_with("avc1") || token.starts_with("avc3") || token == "h264" {
        Some("h264")
    } else if token.starts_with("mp4a.40") || token == "aac" {
        Some("aac")
    } else if token == "mp3" || token == "mp4a.69" || token == "mp4a.6b" {
        Some("mp3")
    } else if token == "vp8" {
        Some("vp8")
    } else if token == "vp9" || token.starts_with("vp09") {
        Some("vp9")
    } else if token.starts_with("av01") || token == "av1" {
        Some("av1")
    } else if token == "opus" {
        Some("opus")
    } else if token == "vorbis" {
        Some("vorbis")
    } else if token == "pcm" || token == "1" {
        Some("pcm")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_caps() -> MediaCapabilities {
        MediaCapabilities {
            sandboxed_probe: true,
            codecs: vec![
                CodecCapability {
                    name: String::from("mp4"),
                    support: CodecSupportLevel::Probably,
                    hardware_accelerated: false,
                    detail: String::from("WMF MP4"),
                },
                CodecCapability {
                    name: String::from("h264"),
                    support: CodecSupportLevel::Probably,
                    hardware_accelerated: true,
                    detail: String::from("H264 MFT"),
                },
                CodecCapability {
                    name: String::from("aac"),
                    support: CodecSupportLevel::Probably,
                    hardware_accelerated: false,
                    detail: String::from("AAC MFT"),
                },
                CodecCapability {
                    name: String::from("mp3"),
                    support: CodecSupportLevel::Probably,
                    hardware_accelerated: false,
                    detail: String::from("MP3 MFT"),
                },
                CodecCapability {
                    name: String::from("pcm"),
                    support: CodecSupportLevel::Probably,
                    hardware_accelerated: false,
                    detail: String::from("PCM WAV"),
                },
                CodecCapability {
                    name: String::from("av1"),
                    support: CodecSupportLevel::Unsupported,
                    hardware_accelerated: false,
                    detail: String::from("Missing AV1 Video Extension"),
                },
            ],
        }
    }

    #[test]
    fn can_play_type_distinguishes_container_and_codecs() {
        let caps = sample_caps();
        assert_eq!(caps.can_play_type("video/mp4"), CodecSupportLevel::Maybe);
        assert_eq!(
            caps.can_play_type("video/mp4; codecs=\"avc1.42E01E, mp4a.40.2\""),
            CodecSupportLevel::Probably
        );
        assert_eq!(
            caps.can_play_type("video/mp4; codecs=\"av01.0.04M.08\""),
            CodecSupportLevel::Unsupported
        );
        assert_eq!(
            caps.can_play_type("audio/mpeg"),
            CodecSupportLevel::Probably
        );
        assert_eq!(caps.can_play_type("audio/wav"), CodecSupportLevel::Probably);
        assert_eq!(
            caps.can_play_type("video/webm; codecs=\"vp9, opus\""),
            CodecSupportLevel::Unsupported
        );
    }
}
