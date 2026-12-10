"""문항에 넣을 자료 그림(말풍선·대화·자료 글·흐름도·탐구 카드·대본)을 JSON으로 만든다.

    python scripts/exam_cards.py cards.json

cards.json은 {"cards": [카드, …]}이고 경로는 모두 이 파일 기준 상대 경로다.
모든 카드에 "type"과 "out"(저장할 PNG)이 필요하다. 글 속 [가]는 네모 친 (가)가 된다. 줄은 자동으로 나눈다.

    speech    text, photo, caption          말풍선 + 사진
    dialogue  speakers: [{name, text, photo}] 두 사람, photo(가운데 사진)
    note      title, text, photo, footer, color  자료 글·편지·안내문
    flow      steps: ["앞 사건", "(가)", "뒤 사건"]
    info      title, photo, rows: [["위치", "…"], …]
    script    title, lines: [["인물", "대사"], ["", "지문"]], photo

사진은 {"file": "a.jpg", "focus": [0.5, 0.3], "source": "주소 또는 출처"} 또는 "a.jpg"로 쓴다.
focus는 잘라 낼 때 남길 곳(가로·세로 0~1)이다. source를 적은 사진은 카드 목록 옆 `<이름>_출처.md`에 모은다.
수식은 그림에 넣지 말고 문항 명세의 $…$로 쓴다(docs/equation-rules.md).

필요: Python 패키지 pillow, Windows 맑은 고딕(다른 글꼴은 --font, --bold).
"""
import argparse
import json
import os
import re
import sys

from PIL import Image, ImageDraw, ImageFont, ImageOps

W = 900  # 카드 폭(px). 시험지에 72mm로 넣으면 본문 40px가 약 9pt가 된다.
INK, GRAY, LINE = (30, 30, 30), (105, 105, 105), (160, 160, 160)
TEXT = 40
COLORS = {
    "cream": ((245, 233, 209), (252, 226, 190)),
    "green": ((222, 234, 212), (199, 219, 186)),
    "lavender": ((239, 238, 248), (214, 211, 235)),
    "blue": ((232, 240, 251), (203, 218, 242)),
    "gray": ((238, 237, 233), (218, 216, 209)),
}
BLANK = re.compile(r"(\[[가-하]\])")


class CardError(Exception):
    pass


class Maker:
    def __init__(self, base, font, bold):
        self.base, self.font_path, self.bold_path = base, font, bold
        self.sources = []
        self.fonts = {}

    def font(self, size, bold=False):
        key = (size, bold)
        if key not in self.fonts:
            self.fonts[key] = ImageFont.truetype(self.bold_path if bold else self.font_path, size)
        return self.fonts[key]

    # ---- 글 ----
    def width(self, text, font):
        return sum(font.size * 2.2 if BLANK.fullmatch(p) else font.getlength(p) for p in BLANK.split(text) if p)

    def fit(self, texts, size, room):
        """가장 긴 어절이 한 줄에 들어가는 글자 크기(26px까지만 줄인다)."""
        words = [w for t in texts for w in t.split()]
        while size > 26 and any(self.width(w, self.font(size)) > room for w in words):
            size -= 1
        return self.font(size)

    def wrap(self, text, font, room):
        """어절 단위로 줄을 나눈다. 폭보다 긴 어절만 글자 단위로 자른다."""
        lines = []
        for raw in text.split("\n"):
            line = ""
            for word in raw.split():
                trial = f"{line} {word}" if line else word
                if self.width(trial, font) <= room:
                    line = trial
                    continue
                if line:
                    lines.append(line)
                while self.width(word, font) > room and len(word) > 1 and not BLANK.search(word):
                    n = max(1, next((i for i in range(1, len(word)) if self.width(word[: i + 1], font) > room), 1))
                    lines.append(word[:n])
                    word = word[n:]
                line = word
            lines.append(line)
        return lines

    def draw_line(self, d, x, cy, text, font, fill=INK):
        for part in BLANK.split(text):
            if BLANK.fullmatch(part):
                w, h = font.size * 2.2, font.size * 0.64
                d.rectangle([x + 3, cy - h, x + w - 4, cy + h], outline=(90, 90, 90), width=2)
                d.text((x + w / 2, cy), f"({part[1]})", font=font, fill=fill, anchor="mm")
                x += w
            elif part:
                d.text((x, cy), part, font=font, fill=fill, anchor="lm")
                x += font.getlength(part)

    def block(self, d, lines, box, font, align="center", lead=1.6, fill=INK):
        x0, y0, x1, y1 = box
        step = font.size * lead
        y = (y0 + y1) / 2 - step * (len(lines) - 1) / 2
        for line in lines:
            x = (x0 + x1 - self.width(line, font)) / 2 if align == "center" else x0
            self.draw_line(d, x, y, line, font, fill)
            y += step

    # ---- 사진 ----
    def photo(self, spec, w, h):
        spec = {"file": spec} if isinstance(spec, str) else spec
        path = os.path.join(self.base, spec["file"])
        try:
            with Image.open(path) as im:
                im = ImageOps.exif_transpose(im).convert("RGB")
        except OSError as e:
            raise CardError(f"사진을 열지 못했습니다: {spec['file']} ({e})") from e
        entry = (spec["file"], spec.get("source"))
        if entry not in self.sources:
            self.sources.append(entry)
        return ImageOps.fit(im, (int(w), int(h)), Image.LANCZOS, centering=tuple(spec.get("focus", (0.5, 0.5))))

    def face(self, im, spec, name, cx, y):
        size = 180
        mask = Image.new("L", (size, size), 0)
        ImageDraw.Draw(mask).rounded_rectangle([0, 0, size - 1, size - 1], 30, fill=255)
        d = ImageDraw.Draw(im)
        if spec:
            im.paste(self.photo(spec, size, size), (int(cx - size / 2), y), mask)
            d.rounded_rectangle([cx - size / 2, y, cx + size / 2, y + size], 30, outline=(80, 80, 90), width=4)
            y += size + 8
        font = self.font(30, True)
        half = font.getlength(name) / 2 + 16
        d.rounded_rectangle([cx - half, y, cx + half, y + 46], 12, fill=(62, 62, 84))
        d.text((cx, y + 22), name, font=font, fill="white", anchor="mm")

    def bubble(self, d, box, tail_x):
        d.rounded_rectangle(box, 28, fill="white", outline=LINE, width=4)
        y = box[3]
        d.polygon([(tail_x - 22, y - 4), (tail_x, y + 32), (tail_x + 22, y - 4)], fill="white")
        d.line([(tail_x - 22, y - 2), (tail_x, y + 32), (tail_x + 22, y - 2)], fill=LINE, width=4)

    # ---- 카드 ----
    def speech(self, c):
        font = self.font(TEXT + 2)
        lines = self.wrap(c["text"], font, W - 130)
        bottom = int(12 + 60 + len(lines) * font.size * 1.6)
        photo_h = 400 if c.get("photo") else 0
        im = Image.new("RGB", (W, bottom + 50 + photo_h), "white")
        d = ImageDraw.Draw(im)
        self.bubble(d, (12, 12, W - 12, bottom), W * 0.72)
        self.block(d, lines, (12, 12, W - 12, bottom), font)
        if photo_h:
            x0, x1, y0, y1 = 150, W - 150, bottom + 46, bottom + 46 + photo_h - 4
            d.rectangle([x0, y0, x1, y1], fill=(250, 248, 240), outline=(90, 90, 90), width=6)
            cap = 54 if c.get("caption") else 0
            im.paste(self.photo(c["photo"], x1 - x0 - 14, y1 - y0 - 14 - cap), (x0 + 7, y0 + 7))
            if cap:
                d.text(((x0 + x1) / 2, y1 - 32), c["caption"], font=self.font(30), fill=(50, 50, 50), anchor="mm")
        return im

    def dialogue(self, c):
        people = c["speakers"]
        if len(people) != 2:
            raise CardError("dialogue의 speakers는 두 명입니다.")
        font = self.fit([p["text"] for p in people], TEXT, 426 - 44)
        wraps = [self.wrap(p["text"], font, 426 - 44) for p in people]
        bottom = int(12 + 56 + max(map(len, wraps)) * font.size * 1.55)
        has_face = any(p.get("photo") for p in people) or c.get("photo")
        im = Image.new("RGB", (W, bottom + (290 if has_face else 100)), "white")
        d = ImageDraw.Draw(im)
        for i, (p, lines) in enumerate(zip(people, wraps)):
            x = 12 + i * 450
            self.bubble(d, (x, 12, x + 426, bottom), x + (190 if i == 0 else 236))
            self.block(d, lines, (x, 12, x + 426, bottom), font, lead=1.55)
            self.face(im, p.get("photo"), p["name"], x + (150 if i == 0 else 276), bottom + 42)
        if c.get("photo"):
            im.paste(self.photo(c["photo"], 240, 226), (330, bottom + 42))
            d.rectangle([327, bottom + 39, 573, bottom + 271], outline=(90, 90, 90), width=5)
        return im

    def note(self, c):
        name = c.get("color", "cream")
        if name not in COLORS:
            raise CardError(f"color는 {', '.join(COLORS)} 가운데 하나입니다.")
        bg, band = COLORS[name]
        font = self.font(TEXT)
        photo_w = 270 if c.get("photo") else 0
        lines = self.wrap(c["text"], font, W - 80 - (photo_w + 25 if photo_w else 0))
        top = 110 if c.get("title") else 30
        body = int(max(len(lines) * font.size * 1.7 + 20, 420 if photo_w else 0))
        im = Image.new("RGB", (W, top + body + (70 if c.get("footer") else 30)), bg)
        d = ImageDraw.Draw(im)
        if c.get("title"):
            d.rectangle([20, 20, W - 20, 92], fill=band)
            d.text((40, 56), c["title"], font=self.font(42, True), fill=INK, anchor="lm")
        self.block(d, lines, (40, top, W - 40, top + body), font, "left", 1.7)
        if photo_w:
            im.paste(self.photo(c["photo"], photo_w, body), (W - 30 - photo_w, top))
        if c.get("footer"):
            d.text((W - 30, im.height - 34), c["footer"], font=self.font(28), fill=GRAY, anchor="rm")
        return im

    def flow(self, c):
        steps = c["steps"]
        if not 2 <= len(steps) <= 4:
            raise CardError("flow의 steps는 2~4개입니다.")
        gap = 52
        bw = (W - 20 - gap * (len(steps) - 1)) / len(steps)
        font = self.fit(steps, TEXT + 2, bw - 24)
        wraps = [self.wrap(s, font, bw - 24) for s in steps]
        h = int(max(260, max(map(len, wraps)) * font.size * 1.6 + 70))
        im = Image.new("RGB", (W, h + 20), "white")
        d = ImageDraw.Draw(im)
        for i, (step, lines) in enumerate(zip(steps, wraps)):
            x = 10 + i * (bw + gap)
            blank = re.fullmatch(r"\([가-하]\)", step.strip())
            box = (x, 10, x + bw, 10 + h)
            d.rounded_rectangle(box, 26, fill="white" if blank else (255, 252, 235), outline=LINE, width=4)
            self.block(d, lines, box, self.font(56, True) if blank else font)
            if i:
                d.polygon([(x - 38, h / 2 - 16), (x - 12, h / 2 + 10), (x - 38, h / 2 + 36)], fill=(40, 40, 40))
        return im

    def info(self, c):
        font, label = self.font(TEXT - 2), self.font(34, True)
        rows = [(k, self.wrap(v, font, W - 360)) for k, v in c["rows"]]
        photo_h = 300 if c.get("photo") else 0
        heights = [max(66, int(len(v) * font.size * 1.45)) + 30 for _, v in rows]
        top = 130 + (photo_h + 30 if photo_h else 0)
        im = Image.new("RGB", (W, top + sum(heights) + 40), "white")
        d = ImageDraw.Draw(im)
        d.rounded_rectangle([12, 12, W - 12, im.height - 12], 30, fill=COLORS["blue"][0], outline=(105, 125, 165), width=4)
        d.text((56, 70), c["title"], font=self.font(44, True), fill=(40, 55, 100), anchor="lm")
        d.line([(56, 112), (W - 56, 112)], fill=(130, 150, 190), width=3)
        if photo_h:
            im.paste(self.photo(c["photo"], W - 112, photo_h), (56, 130))
        y = top
        for (key, lines), h in zip(rows, heights):
            d.rounded_rectangle([56, y, 264, y + 64], 14, fill=(88, 108, 155))
            d.text((160, y + 31), key, font=label, fill="white", anchor="mm")
            self.block(d, lines, (292, y, W - 56, y + max(64, h - 30)), font, "left", 1.45)
            y += h
        return im

    def script(self, c):
        font, who_font = self.font(TEXT - 2), self.font(TEXT - 2, True)
        rows, y, who_colors = [], 110, {}
        palette = [(135, 30, 30), (35, 55, 135), (30, 100, 60), (110, 60, 120)]
        for who, text in c["lines"]:
            if who:
                color = who_colors.setdefault(who, palette[len(who_colors) % len(palette)])
                rows.append((40, y + 28, who, who_font, color))
                y += 60
            x, body, fill = (90, text, INK) if who else (40, f"({text})", GRAY)
            for line in self.wrap(body, font, W - 40 - x):
                rows.append((x, y + 28, line, font, fill))
                y += 58
            y += 18
        photo_h = 270 if c.get("photo") else 0
        im = Image.new("RGB", (W, y + photo_h + 30), COLORS["gray"][0])
        d = ImageDraw.Draw(im)
        d.text((40, 58), c["title"], font=self.font(44, True), fill=INK, anchor="lm")
        for x, cy, text, f, fill in rows:
            self.draw_line(d, x, cy, text, f, fill)
        if photo_h:
            im.paste(self.photo(c["photo"], W - 80, photo_h), (40, y))
        return im


KINDS = ("speech", "dialogue", "note", "flow", "info", "script")


def main():
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
        sys.stderr.reconfigure(encoding="utf-8")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("cards", help="카드 목록 JSON")
    ap.add_argument("--font", default=r"C:\Windows\Fonts\malgun.ttf")
    ap.add_argument("--bold", default=r"C:\Windows\Fonts\malgunbd.ttf")
    a = ap.parse_args()
    with open(a.cards, encoding="utf-8-sig") as f:
        cards = json.load(f)["cards"]
    base = os.path.dirname(os.path.abspath(a.cards))
    maker = Maker(base, a.font, a.bold)
    for i, c in enumerate(cards):
        try:
            if c.get("type") not in KINDS:
                raise CardError(f"type은 {', '.join(KINDS)} 가운데 하나입니다.")
            out = os.path.join(base, c["out"])
            image = getattr(maker, c["type"])(c)
        except (CardError, KeyError) as e:
            message = f"{e.args[0]} 항목이 없습니다." if isinstance(e, KeyError) else str(e)
            print(f"cards[{i}]: {message}", file=sys.stderr)
            return 1
        os.makedirs(os.path.dirname(out), exist_ok=True)
        image.save(out)
        print(f"{c['out']} {image.width}x{image.height}")
    if maker.sources:
        path = os.path.splitext(os.path.abspath(a.cards))[0] + "_출처.md"
        with open(path, "w", encoding="utf-8") as f:
            f.write("# 사진 출처\n\n")
            f.writelines(f"- {name}: {source or '출처 없음(확인 필요)'}\n" for name, source in maker.sources)
        print(f"출처 {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
