use crate::{Bitmap, LabelMode, LabelProfile, Result, check_batch};

pub fn media_commands(profile: &LabelProfile) -> Result<Vec<u8>> {
    profile.dimensions()?;
    let mode = match profile.mode {
        LabelMode::Direct => "D",
        LabelMode::Transfer => "T",
    };
    let mut text = format!(
        "^Q{},{}\r\n^W{}\r\n^A{mode}\r\n",
        profile.q_length, profile.q_gap, profile.window_mm
    );
    if let Some(v) = profile.darkness {
        text.push_str(&format!("^H{v}\r\n"));
    }
    if let Some(v) = profile.speed {
        text.push_str(&format!("^S{v}\r\n"));
    }
    Ok(text.into_bytes())
}

/// Одно задание, один заголовок, несколько форматов. Между ними датчик находит следующий зазор.
pub fn build_job(profile: &LabelProfile, labels: &[Bitmap], copies: u16) -> Result<Vec<u8>> {
    check_batch(labels.len(), copies, profile)?;
    let mut out = media_commands(profile)?;
    out.extend_from_slice(b"^C1\r\n");
    for bits in labels {
        bits.validate(profile)?;
        out.extend_from_slice(
            format!(
                "^P{copies}\r\n^L\r\nQ0,0,{},{}\r\n",
                bits.stride, bits.height
            )
            .as_bytes(),
        );
        out.extend_from_slice(&bits.data);
        out.extend_from_slice(b"\r\nE\r\n");
    }
    Ok(out)
}
