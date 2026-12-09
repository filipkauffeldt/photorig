#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PcmClip {
    pub(crate) sample_rate: u32,
    pub(crate) channels: u16,
    pub(crate) samples: Vec<i16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum WavError {
    #[error("not a WAV file")]
    NotAWavFile,
    #[error("unsupported WAV encoding")]
    UnsupportedEncoding,
    #[error("the WAV file has no sound")]
    NoSound,
}

const PCM: u16 = 1;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;
const EXTENSIBLE_SUBFORMAT_OFFSET: usize = 24;

#[derive(Clone, Copy)]
struct Format {
    encoding: u16,
    channels: u16,
    sample_rate: u32,
    bits: u16,
}

pub(crate) fn parse_wav(bytes: &[u8]) -> Result<PcmClip, WavError> {
    let chunks = chunks_of_wav(bytes)?;
    let format = chunks
        .clone()
        .find(|(id, _)| id == b"fmt ")
        .and_then(|(_, body)| parse_format(body))
        .ok_or(WavError::NotAWavFile)?;
    let (_, data) = chunks
        .clone()
        .find(|(id, _)| id == b"data")
        .ok_or(WavError::NoSound)?;
    let samples = to_16_bit_samples(format, data)?;
    if samples.is_empty() {
        return Err(WavError::NoSound);
    }
    Ok(PcmClip {
        sample_rate: format.sample_rate,
        channels: format.channels,
        samples,
    })
}

fn chunks_of_wav(bytes: &[u8]) -> Result<impl Iterator<Item = ([u8; 4], &[u8])> + Clone, WavError> {
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err(WavError::NotAWavFile);
    }
    let mut rest = &bytes[12..];
    Ok(std::iter::from_fn(move || {
        let id: [u8; 4] = rest.get(..4)?.try_into().ok()?;
        let declared = u32::from_le_bytes(rest.get(4..8)?.try_into().ok()?) as usize;
        // A recorder that lost power leaves a length longer than the file.
        let length = declared.min(rest.len() - 8);
        let body = &rest[8..8 + length];
        rest = rest.get(8 + length + length % 2..).unwrap_or_default();
        Some((id, body))
    }))
}

fn parse_format(body: &[u8]) -> Option<Format> {
    let word = |at: usize| Some(u16::from_le_bytes(body.get(at..at + 2)?.try_into().ok()?));
    let declared = word(0)?;
    let encoding = match declared {
        EXTENSIBLE => word(EXTENSIBLE_SUBFORMAT_OFFSET)?,
        other => other,
    };
    Some(Format {
        encoding,
        channels: word(2)?,
        sample_rate: u32::from_le_bytes(body.get(4..8)?.try_into().ok()?),
        bits: word(14)?,
    })
}

fn to_16_bit_samples(format: Format, data: &[u8]) -> Result<Vec<i16>, WavError> {
    let samples = match (format.encoding, format.bits) {
        (PCM, 8) => data
            .iter()
            .map(|&byte| (i16::from(byte) - 128) << 8)
            .collect(),
        (PCM, 16) => samples_of(data, |pair: [u8; 2]| i16::from_le_bytes(pair)),
        (PCM, 24) => samples_of(data, |[_, middle, high]: [u8; 3]| {
            i16::from_le_bytes([middle, high])
        }),
        (PCM, 32) => samples_of(data, |[_, _, middle, high]: [u8; 4]| {
            i16::from_le_bytes([middle, high])
        }),
        (FLOAT, 32) => samples_of(data, |four: [u8; 4]| {
            (f32::from_le_bytes(four).clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
        }),
        _ => return Err(WavError::UnsupportedEncoding),
    };
    Ok(samples)
}

fn samples_of<const WIDTH: usize>(data: &[u8], to_sample: impl Fn([u8; WIDTH]) -> i16) -> Vec<i16> {
    let (whole_samples, _) = data.as_chunks::<WIDTH>();
    whole_samples
        .iter()
        .map(|&sample| to_sample(sample))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn wav_of(bits: u16, data: &[u8]) -> Vec<u8> {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
        wav.extend(PCM.to_le_bytes());
        wav.extend(1_u16.to_le_bytes());
        wav.extend(8_000_u32.to_le_bytes());
        wav.extend((8_000 * u32::from(bits) / 8).to_le_bytes());
        wav.extend((bits / 8).to_le_bytes());
        wav.extend(bits.to_le_bytes());
        wav.extend(b"data");
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(data);
        let riff_size = (wav.len() - 8) as u32;
        wav[4..8].copy_from_slice(&riff_size.to_le_bytes());
        wav
    }

    #[test]
    fn reads_the_rate_channels_and_samples() {
        let clip = parse_wav(&wav_of(16, &[1, 0, 0xFF, 0xFF])).unwrap();

        assert_eq!((clip.sample_rate, clip.channels), (8_000, 1));
        assert_eq!(clip.samples, [1, -1]);
    }

    #[test]
    fn widens_8_bit_and_narrows_24_bit_samples() {
        let eight = parse_wav(&wav_of(8, &[128, 255])).unwrap();
        let twenty_four = parse_wav(&wav_of(24, &[0xAA, 0x34, 0x12])).unwrap();

        assert_eq!(eight.samples, [0, 127 << 8]);
        assert_eq!(twenty_four.samples, [0x1234]);
    }

    #[test]
    fn plays_what_is_there_of_a_truncated_recording() {
        let mut wav = wav_of(16, &[1, 0, 2, 0, 3, 0]);
        wav.truncate(wav.len() - 2);

        assert_eq!(parse_wav(&wav).unwrap().samples, [1, 2]);
    }

    #[test]
    fn refuses_other_files() {
        assert_eq!(parse_wav(b"memo"), Err(WavError::NotAWavFile));
    }
}
