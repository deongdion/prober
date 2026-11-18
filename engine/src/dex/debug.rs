//! `debug_info_item`: parameter names, source lines and local variables of a method.

use super::reader::{Cursor, ReadResult};

/// What happens at one code address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A new source line starts.
    Line(u32),
    /// Register `reg` now holds a local variable (name, type and generic signature are
    /// string or type indexes).
    StartLocal {
        reg: u32,
        name: Option<u32>,
        ty: Option<u32>,
        signature: Option<u32>,
    },
    EndLocal(u32),
    /// The last local of `reg` that was ended is live again.
    RestartLocal(u32),
}

#[derive(Debug, Default)]
pub struct DebugInfo {
    /// Name string index per declared parameter (not `this`).
    pub params: Vec<Option<u32>>,
    /// Events in address order: (code unit address, event).
    pub events: Vec<(u32, Event)>,
}

/// Limit on events per method: a corrupt item could otherwise describe huge loops.
const MAX_EVENTS: usize = 1 << 20;

/// `uleb128p1`: the value minus one, `None` for `NO_INDEX`.
fn p1(c: &mut Cursor) -> ReadResult<Option<u32>> {
    let v = c.uleb128()?;
    Ok(v.checked_sub(1))
}

/// Reads the item at `off` in `data`. Events stop at the end-of-sequence opcode.
pub fn read(data: &[u8], off: usize) -> ReadResult<DebugInfo> {
    let mut c = Cursor::new(data, off);
    let mut line = c.uleb128()?;
    let count = c.uleb128()? as usize;
    let mut info = DebugInfo {
        params: Vec::with_capacity(count.min(256)),
        events: Vec::new(),
    };
    // Every name is read so that the events start where they should; names past the
    // most a method can have are dropped (each read takes at least one byte).
    for k in 0..count {
        let p = p1(&mut c)?;
        if k < 65536 {
            info.params.push(p);
        }
    }
    let mut addr: u32 = 0;
    while info.events.len() < MAX_EVENTS {
        let op = c.u8()?;
        match op {
            0x00 => break,
            0x01 => addr = addr.wrapping_add(c.uleb128()?),
            0x02 => line = line.wrapping_add(c.sleb128()? as u32),
            0x03 => {
                let reg = c.uleb128()?;
                let name = p1(&mut c)?;
                let ty = p1(&mut c)?;
                info.events.push((
                    addr,
                    Event::StartLocal {
                        reg,
                        name,
                        ty,
                        signature: None,
                    },
                ));
            }
            0x04 => {
                let reg = c.uleb128()?;
                let name = p1(&mut c)?;
                let ty = p1(&mut c)?;
                let signature = p1(&mut c)?;
                info.events.push((
                    addr,
                    Event::StartLocal {
                        reg,
                        name,
                        ty,
                        signature,
                    },
                ));
            }
            0x05 => info.events.push((addr, Event::EndLocal(c.uleb128()?))),
            0x06 => info.events.push((addr, Event::RestartLocal(c.uleb128()?))),
            // Prologue end, epilogue begin: no output.
            0x07 | 0x08 => {}
            // Source file change: rare (inlined code); not shown.
            0x09 => {
                p1(&mut c)?;
            }
            special => {
                let adjusted = (special - 0x0a) as u32;
                line = line
                    .wrapping_add((adjusted % 15) as i32 as u32)
                    .wrapping_sub(4);
                addr = addr.wrapping_add(adjusted / 15);
                info.events.push((addr, Event::Line(line)));
            }
        }
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_locals() {
        // line_start 10, one parameter named string 4 (5 = 4 + 1),
        // special 0x0a+15*0+4 -> line 10, addr 0; start local v1 name 2 type 3 at addr 0;
        // special: addr +2 (2*15), line +1 (5) -> 0x0a + 30 + 5;
        // end local v1; end.
        let data = [10, 1, 5, 0x0e, 0x03, 1, 3, 4, 0x0a + 30 + 5, 0x05, 1, 0x00];
        let info = read(&data, 0).unwrap();
        assert_eq!(info.params, vec![Some(4)]);
        assert_eq!(
            info.events,
            vec![
                (0, Event::Line(10)),
                (
                    0,
                    Event::StartLocal {
                        reg: 1,
                        name: Some(2),
                        ty: Some(3),
                        signature: None
                    }
                ),
                (2, Event::Line(11)),
                (2, Event::EndLocal(1)),
            ]
        );
    }
}
