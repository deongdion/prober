//! Minimal streaming zip writer for already deflated entries (zip64 when needed).
//!
//! Entries are compressed in parallel by the caller and appended here in a fixed order, so
//! the archive is deterministic: fixed timestamps, no extra fields unless zip64 requires them.

use std::{
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

use crate::{Error, Result};

/// One entry ready to be stored: deflated bytes (or the original bytes when deflating does
/// not make them smaller), CRC-32 and size of the original bytes.
pub struct Entry {
    pub name: String,
    pub data: Vec<u8>,
    pub deflated: bool,
    pub crc: u32,
    pub size: u64,
}

/// Deflates `bytes` at `level` (0-9); keeps them stored if that is not smaller.
pub fn entry(name: String, bytes: &[u8], level: u32) -> Entry {
    let crc = crc32fast::hash(bytes);
    let mut enc = flate2::write::DeflateEncoder::new(
        Vec::with_capacity(bytes.len() / 4 + 64),
        flate2::Compression::new(level),
    );
    let deflated = enc
        .write_all(bytes)
        .and_then(|_| enc.finish())
        .ok()
        .filter(|d| d.len() < bytes.len());
    match deflated {
        Some(data) => Entry {
            name,
            data,
            deflated: true,
            crc,
            size: bytes.len() as u64,
        },
        None => Entry {
            name,
            data: bytes.to_vec(),
            deflated: false,
            crc,
            size: bytes.len() as u64,
        },
    }
}

pub struct ZipOut {
    path: PathBuf,
    w: BufWriter<File>,
    offset: u64,
    central: Vec<u8>,
    count: u64,
}

const DOS_DATE: u16 = (1 << 5) | 1; // 1980-01-01
const U32_MAX: u64 = 0xffff_ffff;

impl ZipOut {
    pub fn create(path: &Path) -> Result<Self> {
        let f = File::create(path).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(ZipOut {
            path: path.to_path_buf(),
            w: BufWriter::with_capacity(1 << 20, f),
            offset: 0,
            central: Vec::new(),
            count: 0,
        })
    }

    fn io(&self, source: std::io::Error) -> Error {
        Error::Io {
            path: self.path.clone(),
            source,
        }
    }

    pub fn add(&mut self, e: &Entry) -> Result<()> {
        let name = e.name.as_bytes();
        let csize = e.data.len() as u64;
        if csize >= U32_MAX || e.size >= U32_MAX || name.len() > 0xffff {
            return Err(self.io(std::io::Error::other("zip entry too large")));
        }
        let method: u16 = if e.deflated { 8 } else { 0 };
        let mut h = Vec::with_capacity(30 + name.len());
        h.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        h.extend_from_slice(&20u16.to_le_bytes()); // version needed
        h.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
        h.extend_from_slice(&method.to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes()); // time
        h.extend_from_slice(&DOS_DATE.to_le_bytes());
        h.extend_from_slice(&e.crc.to_le_bytes());
        h.extend_from_slice(&(csize as u32).to_le_bytes());
        h.extend_from_slice(&(e.size as u32).to_le_bytes());
        h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes()); // extra
        h.extend_from_slice(name);
        self.w
            .write_all(&h)
            .and_then(|_| self.w.write_all(&e.data))
            .map_err(|s| self.io(s))?;

        // Central directory record; the offset moves to a zip64 extra field past 4 GiB.
        let big = self.offset >= U32_MAX;
        let c = &mut self.central;
        c.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        c.extend_from_slice(&(if big { 45u16 } else { 20 }).to_le_bytes()); // made by
        c.extend_from_slice(&(if big { 45u16 } else { 20 }).to_le_bytes()); // needed
        c.extend_from_slice(&0x0800u16.to_le_bytes());
        c.extend_from_slice(&method.to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes());
        c.extend_from_slice(&DOS_DATE.to_le_bytes());
        c.extend_from_slice(&e.crc.to_le_bytes());
        c.extend_from_slice(&(csize as u32).to_le_bytes());
        c.extend_from_slice(&(e.size as u32).to_le_bytes());
        c.extend_from_slice(&(name.len() as u16).to_le_bytes());
        c.extend_from_slice(&(if big { 12u16 } else { 0 }).to_le_bytes());
        c.extend_from_slice(&[0; 8]); // comment length, disk, internal and external attributes
        c.extend_from_slice(&[0; 2]);
        c.extend_from_slice(
            &(if big {
                U32_MAX as u32
            } else {
                self.offset as u32
            })
            .to_le_bytes(),
        );
        c.extend_from_slice(name);
        if big {
            c.extend_from_slice(&1u16.to_le_bytes());
            c.extend_from_slice(&8u16.to_le_bytes());
            c.extend_from_slice(&self.offset.to_le_bytes());
        }
        self.offset += h.len() as u64 + csize;
        self.count += 1;
        Ok(())
    }

    /// Writes the central directory and end records.
    pub fn finish(mut self) -> Result<()> {
        let cd_offset = self.offset;
        let cd_size = self.central.len() as u64;
        let mut t = Vec::with_capacity(98);
        if self.count >= 0xffff || cd_offset >= U32_MAX || cd_size >= U32_MAX {
            let z64 = cd_offset + cd_size;
            t.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
            t.extend_from_slice(&44u64.to_le_bytes());
            t.extend_from_slice(&45u16.to_le_bytes());
            t.extend_from_slice(&45u16.to_le_bytes());
            t.extend_from_slice(&[0; 8]); // this disk, central directory disk
            t.extend_from_slice(&self.count.to_le_bytes());
            t.extend_from_slice(&self.count.to_le_bytes());
            t.extend_from_slice(&cd_size.to_le_bytes());
            t.extend_from_slice(&cd_offset.to_le_bytes());
            t.extend_from_slice(&0x0706_4b50u32.to_le_bytes());
            t.extend_from_slice(&0u32.to_le_bytes());
            t.extend_from_slice(&z64.to_le_bytes());
            t.extend_from_slice(&1u32.to_le_bytes());
        }
        t.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        t.extend_from_slice(&[0; 4]);
        let n = self.count.min(0xffff) as u16;
        t.extend_from_slice(&n.to_le_bytes());
        t.extend_from_slice(&n.to_le_bytes());
        t.extend_from_slice(&(cd_size.min(U32_MAX) as u32).to_le_bytes());
        t.extend_from_slice(&(cd_offset.min(U32_MAX) as u32).to_le_bytes());
        t.extend_from_slice(&0u16.to_le_bytes());
        let central = std::mem::take(&mut self.central);
        let r = self
            .w
            .write_all(&central)
            .and_then(|_| self.w.write_all(&t))
            .and_then(|_| self.w.flush());
        r.map_err(|s| self.io(s))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    #[test]
    fn round_trip_with_zip64_count() {
        let dir = std::env::temp_dir().join(format!("redex-zipout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.zip");
        let mut z = super::ZipOut::create(&path).unwrap();
        // More entries than the 16-bit count allows, to exercise the zip64 end records.
        for i in 0..70_000u32 {
            let body = format!("class C{i} {{ int x = {i}; }}\n").repeat(1 + (i % 3) as usize);
            z.add(&super::entry(format!("p/C{i}.java"), body.as_bytes(), 1))
                .unwrap();
        }
        z.add(&super::entry("tiny".into(), b"a", 6)).unwrap();
        z.finish().unwrap();
        let mut a = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        assert_eq!(a.len(), 70_001);
        let mut s = String::new();
        a.by_name("p/C69999.java")
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        assert_eq!(s, "class C69999 { int x = 69999; }\n");
        s.clear();
        a.by_name("tiny").unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s, "a");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
