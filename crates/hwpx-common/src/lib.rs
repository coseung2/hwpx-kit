//! HWPX(한글) 문서 공통 도구.
//!
//! - [`pkg`]: HWPX(zip) 읽기·쓰기, 그림 파일 픽셀 크기
//! - [`xml`]: OWPML 문자열을 구간 단위로 다루는 도구(원본 바이트 보존)
//! - [`replace`]: 글자 모양 경계를 지키는 문구 바꾸기
//! - [`paper`]: 용지 크기 바꾸기(인쇄 '용지에 맞춤'처럼 한 비율로 늘이고 줄임)
//! - [`render`]: rhwp 쪽수·SVG, 한글 2022 자동화 쪽수·PDF

pub mod compose;
pub mod equation;
pub mod latex;
pub mod paper;
pub mod pkg;
pub mod render;
pub mod replace;
pub mod xml;

/// 1mm = 283.465 HWPUNIT
pub const MM: f64 = 283.465;
pub fn mm(v: f64) -> i64 {
    (v * MM).round() as i64
}
pub fn to_mm(u: i64) -> f64 {
    u as f64 / MM
}
