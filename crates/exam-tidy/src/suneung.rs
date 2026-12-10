//! 수능형 양식(`layout.style: "suneung"`)의 제목부·쪽 머리말·쪽번호 상자.
//!
//! 틀 파일 없이 만든다. 제목 상자는 첫 문단에 용지 기준으로 띄워 두어 `answer-key`가 제목 표로 알아본다.

use hwpx_common::{mm, xml};
use rhwp::model::document::Document;
use rhwp::model::style::CharShape;
use std::fmt::Write as _;

/// 제목부에 쓰는 글자 모양 번호
pub struct Shapes {
    pub number: usize,
    top: usize,
    title: usize,
    range: usize,
    running: usize,
    page: usize,
    tiny: usize,
}

const TOP_MM: f64 = 9.0;
const HEADER_MM: f64 = 14.0;
const BOTTOM_MM: f64 = 7.0;
const FOOTER_MM: f64 = 11.0;

/// 쪽 여백을 잡고 글자 모양을 더한다. `normal`은 본문 글자 모양.
pub fn prepare(doc: &mut Document, normal: &CharShape) -> Shapes {
    let page = &mut doc.sections[0].section_def.page_def;
    page.margin_top = mm(TOP_MM) as _;
    page.margin_header = mm(HEADER_MM) as _;
    page.margin_bottom = mm(BOTTOM_MM) as _;
    page.margin_footer = mm(FOOTER_MM) as _;
    let shapes = &mut doc.doc_info.char_shapes;
    let mut add = |size: i32, bold: bool, gothic: bool| {
        let mut c = CharShape { base_size: size, bold, ..normal.clone() };
        if gothic {
            c.font_ids = Default::default(); // 내장 문서의 0번 글꼴: 함초롬돋움
        }
        shapes.push(c);
        shapes.len() - 1
    };
    Shapes {
        number: add(normal.base_size + 200, true, false),
        top: add(1400, false, true),
        title: add(2600, true, true),
        range: add(1800, false, true),
        running: add(1900, true, true),
        page: add(2000, true, false),
        tiny: add(100, false, false),
    }
}

/// 변(왼쪽·오른쪽·위·아래)마다 선 굵기(mm, None이면 선 없음)를 정한 테두리
pub fn border(id: u32, sides: [Option<&str>; 4]) -> String {
    let mut lines = String::new();
    for (side, width) in ["left", "right", "top", "bottom"].iter().zip(sides) {
        let (kind, width) = width.map_or(("NONE", "0.1"), |w| ("SOLID", w));
        write!(lines, r##"<hh:{side}Border type="{kind}" width="{width} mm" color="#000000"/>"##).unwrap();
    }
    format!(
        r##"<hh:borderFill id="{id}" threeD="0" shadow="0" centerLine="NONE" breakCellSeparateLine="0"><hh:slash type="NONE" Crooked="0" isCounter="0"/><hh:backSlash type="NONE" Crooked="0" isCounter="0"/>{lines}<hh:diagonal type="SOLID" width="0.1 mm" color="#000000"/></hh:borderFill>"##
    )
}

pub struct Heading<'a> {
    pub shapes: &'a Shapes,
    /// 가운데·기본 문단 모양
    pub center: usize,
    pub plain: usize,
    /// 테두리: 없음, 가는 네 변, 굵은 아래 선
    pub none: &'a str,
    pub solid: &'a str,
    pub rule: &'a str,
    pub top: Option<&'a str>,
    pub title: &'a str,
    pub subtitle: Option<&'a str>,
    pub period: Option<&'a str>,
    pub width: i64,
    pub next_id: u64,
}

fn run(shape: usize, body: &str) -> String {
    format!(r#"<hp:run charPrIDRef="{shape}">{body}</hp:run>"#)
}

fn text(shape: usize, t: &str) -> String {
    run(shape, &format!("<hp:t>{}</hp:t>", xml::escape(t)))
}

fn para(shape: usize, runs: &str) -> String {
    format!(
        r#"<hp:p id="2147483648" paraPrIDRef="{shape}" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0">{runs}</hp:p>"#
    )
}

fn auto_num(kind: &str) -> String {
    format!(
        r#"<hp:ctrl><hp:autoNum num="1" numType="{kind}"><hp:autoNumFormat type="DIGIT" userChar="" prefixChar="" suffixChar="" supscript="0"/></hp:autoNum></hp:ctrl><hp:t/>"#
    )
}

fn sub_list(inner: &str, align: &str) -> String {
    format!(
        r#"<hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="{align}" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0">{inner}</hp:subList>"#
    )
}

impl Heading<'_> {
    /// 한 줄짜리 표. 칸은 (안쪽 문단, 너비, 테두리). `floating`은 용지 위에서 잰 자리.
    fn row(&mut self, cells: &[(String, i64, &str)], height: i64, floating: Option<i64>) -> String {
        self.next_id += 1;
        let id = self.next_id;
        let width: i64 = cells.iter().map(|c| c.1).sum();
        let pos = match floating {
            Some(y) => format!(
                r#"<hp:pos treatAsChar="0" affectLSpacing="0" flowWithText="0" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="PAPER" horzRelTo="PAPER" vertAlign="TOP" horzAlign="CENTER" vertOffset="{y}" horzOffset="0"/><hp:outMargin left="0" right="0" top="0" bottom="{}"/>"#,
                mm(3.0)
            ),
            None => r#"<hp:pos treatAsChar="1" affectLSpacing="0" flowWithText="1" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="PARA" vertAlign="TOP" horzAlign="LEFT" vertOffset="0" horzOffset="0"/><hp:outMargin left="0" right="0" top="0" bottom="0"/>"#.into(),
        };
        let mut tcs = String::new();
        for (c, (inner, w, fill)) in cells.iter().enumerate() {
            write!(
                tcs,
                r#"<hp:tc name="" header="0" hasMargin="1" protect="0" editable="0" dirty="0" borderFillIDRef="{fill}">{}<hp:cellAddr colAddr="{c}" rowAddr="0"/><hp:cellSpan colSpan="1" rowSpan="1"/><hp:cellSz width="{w}" height="{height}"/><hp:cellMargin left="0" right="0" top="0" bottom="0"/></hp:tc>"#,
                sub_list(inner, "CENTER")
            )
            .unwrap();
        }
        format!(
            r#"<hp:tbl id="{id}" zOrder="{id}" numberingType="TABLE" textWrap="TOP_AND_BOTTOM" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" pageBreak="CELL" repeatHeader="0" rowCnt="1" colCnt="{n}" cellSpacing="0" borderFillIDRef="{none}" noAdjust="0"><hp:sz width="{width}" widthRelTo="ABSOLUTE" height="{height}" heightRelTo="ABSOLUTE" protect="0"/>{pos}<hp:inMargin left="0" right="0" top="0" bottom="0"/><hp:tr>{tcs}</hp:tr></hp:tbl><hp:t/>"#,
            n = cells.len(),
            none = self.none,
        )
    }

    /// 홀수 쪽은 오른쪽, 짝수 쪽은 왼쪽에 쪽번호를 둔 머리말
    fn running(&mut self, id: u32, odd: bool) -> String {
        let s = self.shapes;
        let side = mm(18.0);
        let blank = para(self.center, &text(s.tiny, " "));
        let number = para(self.center, &run(s.page, &auto_num("PAGE")));
        let (left, right) = if odd { (blank, number) } else { (number, blank) };
        let title = para(self.center, &text(s.running, self.title));
        let cells = [(left, side, self.rule), (title, self.width - 2 * side, self.rule), (right, side, self.rule)];
        let table = self.row(&cells, mm(10.0), None);
        let body = para(self.plain, &run(s.tiny, &table));
        let page = if odd { "ODD" } else { "EVEN" };
        format!(
            r#"<hp:ctrl><hp:header id="{id}" applyPageType="{page}">{}</hp:header></hp:ctrl>"#,
            sub_list(&body, "TOP")
        )
    }

    /// 가운데 아래 `쪽 / 전체 쪽` 상자
    fn page_box(&mut self, base: usize) -> String {
        let runs =
            format!("{}{}{}", run(base, &auto_num("PAGE")), text(base, " / "), run(base, &auto_num("TOTAL_PAGE")));
        let cell = para(self.center, &runs);
        let table = self.row(&[(cell, mm(16.0), self.solid)], mm(5.5), None);
        let body = para(self.center, &run(self.shapes.tiny, &table));
        format!(
            r#"<hp:ctrl><hp:footer id="3" applyPageType="BOTH">{}</hp:footer></hp:ctrl>"#,
            sub_list(&body, "BOTTOM")
        )
    }

    fn title_box(&mut self, base: usize) -> String {
        let s = self.shapes;
        let mut inner = String::new();
        if let Some(top) = self.top {
            inner.push_str(&para(self.center, &text(s.top, top)));
        }
        let mut title = text(s.title, self.title);
        if let Some(subtitle) = self.subtitle {
            title.push_str(&text(s.range, &format!("({subtitle})")));
        }
        inner.push_str(&para(self.center, &title));
        let (label_w, name_w) = (mm(14.0), mm(34.0));
        let period = para(self.plain, &text(s.range, self.period.unwrap_or(" ")));
        let cells = [
            (period, self.width - label_w - name_w, self.none),
            (para(self.center, &text(base, "성명")), label_w, self.solid),
            (para(self.center, &text(base, " ")), name_w, self.solid),
        ];
        let row = self.row(&cells, mm(7.0), None);
        inner.push_str(&para(self.plain, &run(s.tiny, &row)));
        // 성명 칸과 아래 굵은 선 사이
        inner.push_str(&para(self.plain, &text(s.tiny, " ")));
        let y = mm(if self.top.is_some() { 12.0 } else { 16.0 });
        self.row(&[(inner, self.width, self.rule)], mm(34.0), Some(y))
    }

    /// 구역 정의 문단에 단 정의·머리말·쪽번호·제목 상자를 넣는다. 새 문단과 마지막 개체 번호를 돌려준다.
    pub fn apply(mut self, section_para: &str, columns: u8, col_gap: i64, base: usize) -> (String, u64) {
        let (gap, line) = match columns {
            2 => (col_gap, r##"<hp:colLine type="SOLID" width="0.12 mm" color="#000000"/>"##),
            _ => (0, ""),
        };
        let col = format!(
            r#"<hp:ctrl><hp:colPr id="" type="NEWSPAPER" layout="LEFT" colCount="{columns}" sameSz="1" sameGap="{gap}">{line}</hp:colPr></hp:ctrl>"#
        );
        let tiny = self.shapes.tiny;
        let hide = r#"<hp:ctrl><hp:pageHiding hideHeader="1" hideFooter="0" hideMasterPage="0" hideBorder="0" hideFill="0" hidePageNum="0"/></hp:ctrl>"#;
        let extra = [
            self.running(1, true),
            self.running(2, false),
            self.page_box(base),
            hide.to_string(),
            self.title_box(base),
        ]
        .concat();
        let end = section_para.find("</hp:secPr>").map_or(0, |p| p + "</hp:secPr>".len());
        let head = regex::Regex::new(r#"<hp:run charPrIDRef="\d+">"#)
            .unwrap()
            .replace(&section_para[..end], format!(r#"<hp:run charPrIDRef="{tiny}">"#))
            .into_owned();
        (format!("{head}{col}</hp:run>{}</hp:p>", run(tiny, &extra)), self.next_id)
    }
}
