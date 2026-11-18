//! `ResTable_config`: the qualifiers of a resource value (`values-en-rUS-night-v21`).

use super::pool::{u16_at, u32_at};

/// Qualifier suffix for a config whose bytes start at `o` (its first field is its size),
/// in the order Android documents: `""` for the default config, else `-en-rUS-v21` style.
pub fn qualifiers(d: &[u8], o: usize) -> String {
    let size = u32_at(d, o).unwrap_or(0) as usize;
    // Fields past the recorded size are zero (absent).
    let end = o.saturating_add(size).min(d.len());
    let b = |off: usize| -> u8 { if o + off < end { d[o + off] } else { 0 } };
    let w = |off: usize| -> u16 {
        if o + off + 2 <= end {
            u16_at(d, o + off).unwrap_or(0)
        } else {
            0
        }
    };
    let mut q: Vec<String> = Vec::new();
    let mcc = w(4);
    let mnc = w(6);
    if mcc != 0 {
        q.push(format!("mcc{mcc:03}"));
        if mnc != 0 {
            // 0xffff means "mnc 00".
            q.push(if mnc == 0xffff {
                "mnc00".into()
            } else {
                format!("mnc{mnc:02}")
            });
        }
    }
    let lang = unpack(b(8), b(9), b'a');
    let region = unpack(b(10), b(11), b'0');
    let script: String = (0..4)
        .map(|k| b(0x24 + k))
        .take_while(|&c| c != 0)
        .map(|c| c as char)
        .collect();
    let variant: String = (0..8)
        .map(|k| b(0x28 + k))
        .take_while(|&c| c != 0)
        .map(|c| c as char)
        .collect();
    if !lang.is_empty() {
        if script.is_empty() && variant.is_empty() && (region.is_empty() || region.len() == 2) {
            q.push(lang.clone());
            if !region.is_empty() {
                q.push(format!("r{region}"));
            }
        } else {
            // BCP 47 form: b+lang+Script+REGION+variant.
            let mut s = format!("b+{lang}");
            for part in [&script, &region, &variant] {
                if !part.is_empty() {
                    s.push('+');
                    s.push_str(part);
                }
            }
            q.push(s);
        }
    }
    // Grammatical gender (API 34; the last byte of the input fields), between the locale
    // and the layout direction.
    match b(0x13) & 0x03 {
        1 => q.push("neuter".into()),
        2 => q.push("feminine".into()),
        3 => q.push("masculine".into()),
        _ => {}
    }
    let screen_layout = b(0x1c);
    match screen_layout & 0xc0 {
        0x40 => q.push("ldltr".into()),
        0x80 => q.push("ldrtl".into()),
        _ => {}
    }
    let sw = w(0x1e);
    if sw != 0 {
        q.push(format!("sw{sw}dp"));
    }
    let wdp = w(0x20);
    if wdp != 0 {
        q.push(format!("w{wdp}dp"));
    }
    let hdp = w(0x22);
    if hdp != 0 {
        q.push(format!("h{hdp}dp"));
    }
    match screen_layout & 0x0f {
        1 => q.push("small".into()),
        2 => q.push("normal".into()),
        3 => q.push("large".into()),
        4 => q.push("xlarge".into()),
        _ => {}
    }
    match screen_layout & 0x30 {
        0x10 => q.push("notlong".into()),
        0x20 => q.push("long".into()),
        _ => {}
    }
    let screen_layout2 = b(0x30);
    match screen_layout2 & 0x03 {
        1 => q.push("notround".into()),
        2 => q.push("round".into()),
        _ => {}
    }
    let color_mode = b(0x31);
    match color_mode & 0x03 {
        1 => q.push("nowidecg".into()),
        2 => q.push("widecg".into()),
        _ => {}
    }
    match color_mode & 0x0c {
        0x04 => q.push("lowdr".into()),
        0x08 => q.push("highdr".into()),
        _ => {}
    }
    match b(0x0c) {
        1 => q.push("port".into()),
        2 => q.push("land".into()),
        3 => q.push("square".into()),
        _ => {}
    }
    let ui_mode = b(0x1d);
    match ui_mode & 0x0f {
        2 => q.push("desk".into()),
        3 => q.push("car".into()),
        4 => q.push("television".into()),
        5 => q.push("appliance".into()),
        6 => q.push("watch".into()),
        7 => q.push("vrheadset".into()),
        _ => {}
    }
    match ui_mode & 0x30 {
        0x10 => q.push("notnight".into()),
        0x20 => q.push("night".into()),
        _ => {}
    }
    match w(0x0e) {
        0 => {}
        120 => q.push("ldpi".into()),
        160 => q.push("mdpi".into()),
        213 => q.push("tvdpi".into()),
        240 => q.push("hdpi".into()),
        320 => q.push("xhdpi".into()),
        480 => q.push("xxhdpi".into()),
        640 => q.push("xxxhdpi".into()),
        0xfffe => q.push("anydpi".into()),
        0xffff => q.push("nodpi".into()),
        d => q.push(format!("{d}dpi")),
    }
    match b(0x0d) {
        1 => q.push("notouch".into()),
        2 => q.push("stylus".into()),
        3 => q.push("finger".into()),
        _ => {}
    }
    let input = b(0x12);
    match input & 0x03 {
        1 => q.push("keysexposed".into()),
        2 => q.push("keyshidden".into()),
        3 => q.push("keyssoft".into()),
        _ => {}
    }
    match b(0x10) {
        1 => q.push("nokeys".into()),
        2 => q.push("qwerty".into()),
        3 => q.push("12key".into()),
        _ => {}
    }
    match input & 0x0c {
        0x04 => q.push("navexposed".into()),
        0x08 => q.push("navhidden".into()),
        _ => {}
    }
    match b(0x11) {
        1 => q.push("nonav".into()),
        2 => q.push("dpad".into()),
        3 => q.push("trackball".into()),
        4 => q.push("wheel".into()),
        _ => {}
    }
    let (sw_px, sh_px) = (w(0x14), w(0x16));
    if sw_px != 0 && sh_px != 0 {
        q.push(format!("{}x{}", sw_px.max(sh_px), sw_px.min(sh_px)));
    }
    let sdk = w(0x18);
    if sdk != 0 {
        q.push(format!("v{sdk}"));
    }
    q.iter().map(|s| format!("-{s}")).collect()
}

/// Language or region: two ASCII letters, or three letters packed into two bytes
/// (high bit set: 5 bits each, offset from `base`).
fn unpack(a: u8, b: u8, base: u8) -> String {
    if a == 0 {
        return String::new();
    }
    if a & 0x80 != 0 {
        let first = b & 0x1f;
        let second = ((a & 0x03) << 3) | ((b & 0xe0) >> 5);
        let third = (a & 0x7c) >> 2;
        return [first, second, third]
            .iter()
            .map(|&c| (c + base) as char)
            .collect();
    }
    [a as char, b as char].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::qualifiers;

    fn config(edit: impl FnOnce(&mut [u8])) -> Vec<u8> {
        let mut c = vec![0u8; 0x40];
        c[0] = 0x40;
        edit(&mut c);
        c
    }

    #[test]
    fn common_qualifiers() {
        assert_eq!(qualifiers(&config(|_| {}), 0), "");
        let c = config(|c| {
            c[8..10].copy_from_slice(b"en");
            c[10..12].copy_from_slice(b"US");
            c[0x18] = 21;
        });
        assert_eq!(qualifiers(&c, 0), "-en-rUS-v21");
        let c = config(|c| {
            c[0x0e..0x10].copy_from_slice(&480u16.to_le_bytes());
            c[0x1d] = 0x20;
            c[0x0c] = 2;
        });
        assert_eq!(qualifiers(&c, 0), "-land-night-xxhdpi");
        let c = config(|c| c[0x1e..0x20].copy_from_slice(&600u16.to_le_bytes()));
        assert_eq!(qualifiers(&c, 0), "-sw600dp");
        let c = config(|c| {
            c[0x13] = 2;
            c[0x18] = 34;
        });
        assert_eq!(qualifiers(&c, 0), "-feminine-v34");
    }
}
