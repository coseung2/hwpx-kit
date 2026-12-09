//! Embedded pictures for the worksheet builder. Display size is independent of pixel size.

use anyhow::{Context, Result, bail, ensure};
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

pub struct Picture {
    pub data: Vec<u8>,
    pub ext: &'static str,
    pub media: &'static str,
    pixels: (u32, u32),
}

const MAX_BYTES: u64 = 32 * 1024 * 1024;

impl Picture {
    pub fn load(path: &Path, width: i64) -> Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_BYTES, "그림 파일은 32 MiB 이하여야 합니다.");
        let format = image::guess_format(&bytes).context("그림 형식을 확인하지 못했습니다.")?;
        let (ext, media) = match format {
            ImageFormat::Png => ("png", "image/png"),
            ImageFormat::Jpeg => ("jpg", "image/jpeg"),
            ImageFormat::Gif => ("gif", "image/gif"),
            ImageFormat::Bmp => ("bmp", "image/bmp"),
            _ => bail!("PNG, JPEG, GIF, BMP 그림만 지원합니다."),
        };
        let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16_384);
        limits.max_image_height = Some(16_384);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().context("그림 헤더를 읽지 못했습니다.")?;
        let pixels = decoder.dimensions();
        ensure!(
            pixels.0 > 0 && pixels.1 > 0 && decoder.total_bytes() <= 128 * 1024 * 1024,
            "그림 해상도가 너무 큽니다."
        );
        let target = ((width + 23) / 24).max(1) as u32; // 7200 HWPUNIT/inch ÷ 300 dpi
        let resize = pixels.0 > target
            && matches!(format, ImageFormat::Jpeg | ImageFormat::Png)
            && !matches!(format, ImageFormat::Png if bytes.windows(4).any(|b| b == b"acTL"))
            && decoder.orientation()? == image::metadata::Orientation::NoTransforms
            && decoder.icc_profile()?.is_none();
        let image = DynamicImage::from_decoder(decoder).context("그림 픽셀을 읽지 못했습니다.")?;
        let data = if resize {
            shrink(&image, format, target).filter(|b| b.len() < bytes.len()).unwrap_or(bytes)
        } else {
            bytes
        };
        Ok(Self { data, ext, media, pixels })
    }

    pub fn height(&self, width: i64) -> i64 {
        (width * i64::from(self.pixels.1) + i64::from(self.pixels.0) / 2) / i64::from(self.pixels.0)
    }

    pub fn paragraph(&self, id: u64, item: &str, para: usize, char_pr: usize, width: i64) -> String {
        let h = self.height(width);
        let (px, py) = hwpx_common::pkg::image_px(&self.data).unwrap_or(self.pixels);
        let (dw, dh) = (i64::from(px) * 75, i64::from(py) * 75);
        format!(
            r#"<hp:p id="2147483648" paraPrIDRef="{para}" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="{char_pr}"><hp:pic id="{id}" zOrder="0" numberingType="PICTURE" textWrap="TOP_AND_BOTTOM" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" href="" groupLevel="0" instid="{inst}" reverse="0"><hp:offset x="0" y="0"/><hp:orgSz width="{width}" height="{h}"/><hp:curSz width="{width}" height="{h}"/><hp:flip horizontal="0" vertical="0"/><hp:rotationInfo angle="0" centerX="{cx}" centerY="{cy}" rotateimage="1"/><hp:renderingInfo><hc:transMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/><hc:scaMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/><hc:rotMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/></hp:renderingInfo><hc:img binaryItemIDRef="{item}" bright="0" contrast="0" effect="REAL_PIC" alpha="0"/><hp:imgRect><hc:pt0 x="0" y="0"/><hc:pt1 x="{width}" y="0"/><hc:pt2 x="{width}" y="{h}"/><hc:pt3 x="0" y="{h}"/></hp:imgRect><hp:imgClip left="0" right="{dw}" top="0" bottom="{dh}"/><hp:inMargin left="0" right="0" top="0" bottom="0"/><hp:imgDim dimwidth="{dw}" dimheight="{dh}"/><hp:effects/><hp:sz width="{width}" widthRelTo="ABSOLUTE" height="{h}" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="1" affectLSpacing="0" flowWithText="1" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="COLUMN" vertAlign="TOP" horzAlign="LEFT" vertOffset="0" horzOffset="0"/><hp:outMargin left="0" right="0" top="0" bottom="0"/></hp:pic><hp:t/></hp:run></hp:p>"#,
            inst = id + 1_000_000,
            cx = width / 2,
            cy = h / 2
        )
    }
}

fn shrink(image: &DynamicImage, format: ImageFormat, target: u32) -> Option<Vec<u8>> {
    let height = ((u64::from(image.height()) * u64::from(target) + u64::from(image.width()) / 2)
        / u64::from(image.width()))
    .max(1) as u32;
    let resized = image.resize_exact(target, height, image::imageops::FilterType::Lanczos3);
    let mut out = Vec::new();
    if format == ImageFormat::Png {
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(resized.as_bytes(), target, height, resized.color().into())
            .ok()?;
    } else {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&resized).ok()?;
    }
    Some(out)
}
