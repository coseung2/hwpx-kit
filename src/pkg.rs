//! HWPX(zip) 읽기·쓰기. 항목 순서와 압축 방식을 원본대로 유지한다(mimetype은 무압축 첫 항목).

use anyhow::{Context, Result, bail};
use std::io::{Read, Write};

pub struct Entry {
    pub name: String,
    pub data: Vec<u8>,
    pub stored: bool,
}

pub struct Hwpx {
    pub entries: Vec<Entry>,
}

impl Hwpx {
    pub fn open(path: &std::path::Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("파일을 읽지 못함: {}", path.display()))?;
        Self::from_bytes(&bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).context("HWPX(zip)로 열 수 없음")?;
        let mut entries = Vec::new();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i)?;
            let name = f.name()?.to_string();
            let mut data = Vec::new();
            f.read_to_end(&mut data)?;
            entries.push(Entry {
                name,
                stored: f.compression() == zip::CompressionMethod::Stored,
                data,
            });
        }
        if !entries.iter().any(|e| e.name == "Contents/section0.xml") {
            bail!("Contents/section0.xml 이 없음: HWPX 시험지가 아닌 것 같음");
        }
        Ok(Self { entries })
    }

    pub fn get(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    pub fn text(&self, name: &str) -> Result<String> {
        let e = self.get(name).with_context(|| format!("{name} 없음"))?;
        Ok(String::from_utf8(e.data.clone())?)
    }

    pub fn set_text(&mut self, name: &str, s: String) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.name == name) {
            e.data = s.into_bytes();
        }
    }

    pub fn section_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .entries
            .iter()
            .filter(|e| e.name.starts_with("Contents/section") && e.name.ends_with(".xml"))
            .map(|e| e.name.clone())
            .collect();
        v.sort_by_key(|n| n.trim_start_matches("Contents/section").trim_end_matches(".xml").parse::<u32>().unwrap_or(0));
        v
    }

    /// binaryItemIDRef(예: image3) → BinData 항목.
    pub fn bin_item(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| {
            e.name.starts_with("BinData/") && e.name["BinData/".len()..].split('.').next() == Some(id)
        })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            for e in &self.entries {
                let method = if e.stored { zip::CompressionMethod::Stored } else { zip::CompressionMethod::Deflated };
                let opt = zip::write::SimpleFileOptions::default().compression_method(method);
                w.start_file(e.name.as_str(), opt)?;
                w.write_all(&e.data)?;
            }
            w.finish()?;
        }
        Ok(buf.into_inner())
    }

    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        let bytes = self.to_bytes()?;
        std::fs::write(path, bytes).with_context(|| format!("저장 실패(한글에서 열려 있나요?): {}", path.display()))
    }
}

/// PNG·JPEG·GIF·BMP 머리에서 픽셀 크기.
pub fn image_px(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() > 24 && &data[..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes(data[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(data[20..24].try_into().ok()?);
        return Some((w, h));
    }
    if data.len() > 10 && &data[..6] == b"GIF89a" || data.len() > 10 && &data[..6] == b"GIF87a" {
        return Some((u16::from_le_bytes([data[6], data[7]]) as u32, u16::from_le_bytes([data[8], data[9]]) as u32));
    }
    if data.len() > 26 && &data[..2] == b"BM" {
        let w = i32::from_le_bytes(data[18..22].try_into().ok()?);
        let h = i32::from_le_bytes(data[22..26].try_into().ok()?);
        return Some((w.unsigned_abs(), h.unsigned_abs()));
    }
    if data.len() > 4 && data[0] == 0xFF && data[1] == 0xD8 {
        let mut i = 2;
        while i + 9 < data.len() {
            if data[i] != 0xFF {
                i += 1;
                continue;
            }
            let m = data[i + 1];
            if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) || m == 0xFF {
                i += if m == 0xFF { 1 } else { 2 };
                continue;
            }
            let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
            if matches!(m, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
                let h = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
                let w = u16::from_be_bytes([data[i + 7], data[i + 8]]) as u32;
                return Some((w, h));
            }
            i += 2 + len;
        }
    }
    None
}
