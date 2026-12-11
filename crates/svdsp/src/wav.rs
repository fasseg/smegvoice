//! Minimal WAV reader/writer (mono mixdown).

use std::path::Path;

/// Reads a PCM (8/16/24/32-bit int) or 32-bit float WAV file, mixed down to mono.
/// Returns (samples, sample rate).
pub fn read_wav(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let d = std::fs::read(path).map_err(|e| format!("cannot open file: {e}"))?;
    let u16_at = |o: usize| u16::from_le_bytes([d[o], d[o + 1]]) as u32;
    let u32_at = |o: usize| u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    if d.len() < 12 || &d[0..4] != b"RIFF" || &d[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    let mut pos = 12;
    let (mut fmt, mut ch, mut rate, mut bits) = (0u32, 0usize, 0u32, 0usize);
    while pos + 8 <= d.len() {
        let sz = u32_at(pos + 4) as usize;
        let body = pos + 8;
        let id = &d[pos..pos + 4];
        if id == b"fmt " && body + 16 <= d.len() {
            fmt = u16_at(body);
            ch = u16_at(body + 2) as usize;
            rate = u32_at(body + 4);
            bits = u16_at(body + 14) as usize;
            if fmt == 0xFFFE && sz >= 26 && body + 26 <= d.len() {
                fmt = u16_at(body + 24);
            }
        } else if id == b"data" {
            if ch == 0 || bits == 0 {
                return Err("data before fmt".into());
            }
            let end = d.len().min(body + sz);
            let bps = bits / 8;
            let frame = bps * ch;
            let frames = end.saturating_sub(body) / frame;
            let mut out = vec![0.0f32; frames];
            for (i, o) in out.iter_mut().enumerate() {
                let mut acc = 0.0f32;
                for c in 0..ch {
                    let s = &d[body + i * frame + c * bps..];
                    let v = match (fmt, bits) {
                        (3, 32) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                        (1, 16) => i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0,
                        (1, 24) => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
                        (1, 32) => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0,
                        (1, 8) => (s[0] as f32 - 128.0) / 128.0,
                        _ => return Err("unsupported sample format".into()),
                    };
                    acc += v;
                }
                *o = acc / ch as f32;
            }
            return Ok((out, rate));
        }
        pos = body + sz + (sz & 1);
    }
    Err("no data chunk".into())
}

/// Writes 16-bit PCM mono.
pub fn write_wav(path: &Path, samples: &[f32], rate: u32) -> Result<(), String> {
    let data_size = (samples.len() * 2) as u32;
    let mut o = Vec::with_capacity(44 + samples.len() * 2);
    o.extend_from_slice(b"RIFF");
    o.extend_from_slice(&(36 + data_size).to_le_bytes());
    o.extend_from_slice(b"WAVEfmt ");
    o.extend_from_slice(&16u32.to_le_bytes());
    o.extend_from_slice(&1u16.to_le_bytes());
    o.extend_from_slice(&1u16.to_le_bytes());
    o.extend_from_slice(&rate.to_le_bytes());
    o.extend_from_slice(&(rate * 2).to_le_bytes());
    o.extend_from_slice(&2u16.to_le_bytes());
    o.extend_from_slice(&16u16.to_le_bytes());
    o.extend_from_slice(b"data");
    o.extend_from_slice(&data_size.to_le_bytes());
    for &v in samples {
        o.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, o).map_err(|e| format!("cannot write file: {e}"))
}
