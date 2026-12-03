//! 그림(hp:pic) 읽기와 크기·배치 고치기 (규칙 R5·R6).

use hwpx_common::{pkg::Hwpx, xml};

#[derive(Debug, Clone)]
pub struct Pic {
    pub w: i64,
    pub h: i64,
    pub org_w: i64,
    pub org_h: i64,
    pub treat_as_char: bool,
    pub wrap: String,
    /// 원본 이미지(자르기 반영)의 가로/세로 비율
    pub true_ratio: Option<f64>,
    pub name: String,
}

fn num(s: &str, tag: &str, a: &str) -> i64 {
    xml::first_open_tag(s, tag).and_then(|(_, t)| xml::attr(t, a)).and_then(|v| v.parse().ok()).unwrap_or(0)
}

impl Pic {
    pub fn read(pic: &str, pkg: &Hwpx) -> Pic {
        let open = &pic[..pic.find('>').unwrap() + 1];
        let id = xml::first_open_tag(pic, "hc:img").and_then(|(_, t)| xml::attr(t, "binaryItemIDRef")).unwrap_or("");
        let px = pkg.bin_item(id).and_then(|e| hwpx_common::pkg::image_px(&e.data));
        let (dw, dh) = (num(pic, "hp:imgDim", "dimwidth"), num(pic, "hp:imgDim", "dimheight"));
        let (cl, cr, ct, cb) = (
            num(pic, "hp:imgClip", "left"),
            num(pic, "hp:imgClip", "right"),
            num(pic, "hp:imgClip", "top"),
            num(pic, "hp:imgClip", "bottom"),
        );
        let true_ratio = px.map(|(pw, ph)| {
            if dw > 0 && dh > 0 && cr > cl && cb > ct {
                ((cr - cl) as f64 / dw as f64 * pw as f64) / ((cb - ct) as f64 / dh as f64 * ph as f64)
            } else {
                pw as f64 / ph as f64
            }
        });
        let name = pkg.bin_item(id).map(|e| e.name.trim_start_matches("BinData/").to_string()).unwrap_or_default();
        Pic {
            w: num(pic, "hp:sz", "width"),
            h: num(pic, "hp:sz", "height"),
            org_w: num(pic, "hp:orgSz", "width"),
            org_h: num(pic, "hp:orgSz", "height"),
            treat_as_char: xml::first_open_tag(pic, "hp:pos").and_then(|(_, t)| xml::attr(t, "treatAsChar"))
                == Some("1"),
            wrap: xml::attr(open, "textWrap").unwrap_or("").to_string(),
            true_ratio,
            name,
        }
    }

    /// 표시 비율이 원본과 얼마나 다른가(0.05 = 5%).
    pub fn distortion(&self) -> Option<f64> {
        let r = self.true_ratio?;
        if self.w <= 0 || self.h <= 0 {
            return None;
        }
        Some(((self.w as f64 / self.h as f64) / r - 1.0).abs())
    }
}

fn fmt_scale(v: f64) -> String {
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// 그림 크기를 (w, h)로 바꾸고 글자처럼·위아래 배치로 둔다.
pub fn rewrite(pic: &str, w: i64, h: i64, org_w: i64, org_h: i64) -> String {
    let mut s = xml::map_open_tags(pic, "hp:pic", |t| xml::set_attr(t, "textWrap", "TOP_AND_BOTTOM"));
    s = xml::map_open_tags(&s, "hp:sz", |t| {
        xml::set_attr(&xml::set_attr(t, "width", &w.to_string()), "height", &h.to_string())
    });
    s = xml::map_open_tags(&s, "hp:curSz", |t| {
        xml::set_attr(&xml::set_attr(t, "width", &w.to_string()), "height", &h.to_string())
    });
    if org_w > 0 && org_h > 0 {
        let (sx, sy) = (fmt_scale(w as f64 / org_w as f64), fmt_scale(h as f64 / org_h as f64));
        s = xml::map_open_tags(&s, "hc:scaMatrix", |t| xml::set_attr(&xml::set_attr(t, "e1", &sx), "e5", &sy));
    }
    s = xml::map_open_tags(&s, "hp:pos", |t| {
        let t = xml::set_attr(t, "treatAsChar", "1");
        let t = xml::set_attr(&t, "vertRelTo", "PARA");
        xml::set_attr(&t, "flowWithText", "1")
    });
    s
}

/// 문자열 안의 모든 그림 요소 구간.
pub fn spans(s: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = s[i..].find("<hp:pic ") {
        let st = i + off;
        match xml::element_end(s, st, "hp:pic") {
            Some(e) => {
                out.push((st, e));
                i = e;
            }
            None => break,
        }
    }
    out
}
