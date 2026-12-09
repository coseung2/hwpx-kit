"""한두 글자 낱말이 혼자 다음 줄(또는 다음 쪽)로 넘어간 문단의 자간을 줄인다.

규칙: docs/line-break-rules.md

    python scripts/tighten_orphans.py 입력.hwpx 출력.hwpx [--dry] [--short 2] [--step 2] [--floor -15]

- 실제 줄바꿈은 한글로 PDF를 만들어(`exam-tidy hancom --pdf`) 줄 좌표로 판단한다.
  HWPX 안의 linesegarray는 고친 문단에서 다시 계산되지 않으므로 믿지 않는다.
- 걸린 문단의 모든 글자 모양(charPr) 자간을 --step%씩 낮춘 복제본으로 바꾸고 다시 확인한다.
- --floor까지 줄여도 안 맞는 문단(주로 좁은 표 칸)은 원래 자간으로 되돌린다.
- 좁은 칸에서 일부러 나눈 줄(앞 줄이 4글자 미만, 예: 정보/과학/교육부)은 건드리지 않는다.

필요: Windows + 한글 2022(자동화), Python 패키지 lxml, pymupdf.
"""
import argparse
import copy
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile

import pymupdf
from lxml import etree

HP = 'http://www.hancom.co.kr/hwpml/2011/paragraph'
HH = 'http://www.hancom.co.kr/hwpml/2011/head'
Q = lambda t: '{%s}%s' % (HP, t)
H = lambda t: '{%s}%s' % (HH, t)
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SECTION = re.compile(r'Contents/section\d+\.xml')
norm = lambda s: re.sub(r'\s+', '', s)


def render_pdf(hwpx, pdf):
    subprocess.run(['cargo', 'run', '--locked', '--quiet', '-p', 'exam-tidy', '--', 'hancom',
                    os.path.abspath(hwpx), '--pdf', os.path.abspath(pdf)],
                   cwd=ROOT, check=True, capture_output=True)


def pdf_pages(pdf):
    """쪽별 (bbox, 줄 글) 목록. 두 쪽 모아찍기(가로 쪽)는 왼쪽·오른쪽 쪽으로 나눈다."""
    pages = []
    for page in pymupdf.open(pdf):
        lines = []
        for b in page.get_text('dict')['blocks']:
            for l in b.get('lines', []):
                t = ''.join(s['text'] for s in l['spans'])
                if t.strip():
                    lines.append((l['bbox'], t))
        w = page.rect.width
        if w > page.rect.height:
            pages.append([x for x in lines if x[0][0] < w / 2])
            pages.append([x for x in lines if x[0][0] >= w / 2])
        else:
            pages.append(lines)
    return pages


def find_orphans(pdf, short):
    """(쪽, 앞 줄, 혼자 넘어간 줄) 목록."""
    out = []
    pages = pdf_pages(pdf)
    for pno, lines in enumerate(pages):
        top = min((bb[1] for bb, _ in lines), default=0)
        for bb, t in lines:
            cur = t.strip()
            core = re.sub(r'[\s.,()·]', '', cur)
            if not (0 < len(core) <= short and ' ' not in cur):
                continue
            h = bb[3] - bb[1]
            above = [(b2, t2) for b2, t2 in lines
                     if bb[1] - h * 2.6 < b2[1] < bb[1] - h * 0.5
                     and b2[0] <= bb[0] + h * 2 and b2[2] > bb[0]]
            if above:
                _, prev = max(above, key=lambda x: x[0][1])
            elif abs(bb[1] - top) < 1 and pno > 0 and pages[pno - 1]:
                _, prev = max(pages[pno - 1], key=lambda x: x[0][3])  # 쪽 맨 위 줄
            else:
                continue
            if len(norm(prev)) < 4:
                continue  # 좁은 칸의 의도된 줄나눔
            out.append((pno + 1, prev, cur))
    return out


def para_text(p):
    return norm(''.join(t.text or '' for t in p.findall('.//' + Q('t'))
                        if t.getparent().getparent() is p))


def load(path):
    z = zipfile.ZipFile(path)
    files = {n: z.read(n) for n in z.namelist()}
    order = z.namelist()
    z.close()
    return files, order


def save(path, files, order):
    with zipfile.ZipFile(path, 'w') as o:
        for n in order:
            o.writestr(n, files[n], compress_type=zipfile.ZIP_STORED if n == 'mimetype' else zipfile.ZIP_DEFLATED)


def match(secs, prev, short):
    """앞 줄 + 넘어간 줄이 문단 끝과 맞는 문단 (구역 이름, 문단 번호)."""
    key = norm(prev) + norm(short)
    key = key[-min(len(key), 12):]
    hits = []
    for n, r in secs.items():
        for i, p in enumerate(r.iter(Q('p'))):
            txt = para_text(p)
            if txt.endswith(key) and len(txt) > len(norm(short)):
                hits.append((n, i))
    return hits[0] if len(hits) == 1 else None


def tighten(src, dst, orphans, step, floor):
    files, order = load(src)
    hd = etree.fromstring(files['Contents/header.xml'])
    cps = hd.find('.//' + H('charProperties'))
    cpm = {c.get('id'): c for c in cps}
    nid = [max(int(i) for i in cpm) + 1]
    cache = {}

    def tighter(cid):
        if cid in cache:
            return cache[cid]
        cur = int(cpm[cid].find(H('spacing')).get('hangul'))
        if cur - step < floor:
            cache[cid] = None
            return None
        n = copy.deepcopy(cpm[cid])
        n.set('id', str(nid[0]))
        sp = n.find(H('spacing'))
        for k in sp.attrib:
            sp.set(k, str(int(sp.get(k)) - step))
        cps.append(n)
        cpm[n.get('id')] = n
        cache[cid] = n.get('id')
        nid[0] += 1
        return cache[cid]

    secs = {n: etree.fromstring(files[n]) for n in order if SECTION.match(n)}
    changed = set()
    for _, prev, short in orphans:
        hit = match(secs, prev, short)
        if not hit or hit in changed:
            continue
        p = list(secs[hit[0]].iter(Q('p')))[hit[1]]
        moved = False
        for run in p.findall(Q('run')):
            t = tighter(run.get('charPrIDRef'))
            if t:
                run.set('charPrIDRef', t)
                moved = True
        for ls in p.findall(Q('linesegarray')):
            p.remove(ls)
        if moved:
            changed.add(hit)
    cps.set('itemCnt', str(len(cps)))
    files['Contents/header.xml'] = etree.tostring(hd, xml_declaration=True, encoding='UTF-8', standalone=True)
    for n, r in secs.items():
        files[n] = etree.tostring(r, xml_declaration=True, encoding='UTF-8', standalone=True)
    save(dst, files, order)
    return changed


def restore(original, current, dst, keys):
    """keys 문단의 글자 모양을 original 상태로 되돌린다."""
    a_files, _ = load(original)
    files, order = load(current)
    for n in {k[0] for k in keys}:
        a = list(etree.fromstring(a_files[n]).iter(Q('p')))
        r = etree.fromstring(files[n])
        b = list(r.iter(Q('p')))
        for sec, i in keys:
            if sec != n:
                continue
            for x, y in zip(a[i].findall(Q('run')), b[i].findall(Q('run'))):
                y.set('charPrIDRef', x.get('charPrIDRef'))
            for ls in b[i].findall(Q('linesegarray')):
                b[i].remove(ls)
        files[n] = etree.tostring(r, xml_declaration=True, encoding='UTF-8', standalone=True)
    save(dst, files, order)


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument('src')
    ap.add_argument('dst')
    ap.add_argument('--dry', action='store_true', help='찾기만 하고 고치지 않는다')
    ap.add_argument('--short', type=int, default=2, help='혼자 넘어간 줄로 볼 최대 글자 수 (기본 2)')
    ap.add_argument('--step', type=int, default=2, help='한 번에 줄일 자간 %% (기본 2)')
    ap.add_argument('--floor', type=int, default=-15, help='자간 하한 %% (기본 -15)')
    ap.add_argument('--rounds', type=int, default=8)
    args = ap.parse_args()

    work = tempfile.mkdtemp(prefix='tighten-')
    cur, touched = args.src, set()
    try:
        for it in range(args.rounds):
            pdf = os.path.join(work, f'r{it}.pdf')
            render_pdf(cur, pdf)
            files, order = load(cur)
            secs = {n: etree.fromstring(files[n]) for n in order if SECTION.match(n)}
            orph = [o for o in find_orphans(pdf, args.short) if match(secs, o[1], o[2])]
            print(f'{it}회: 혼자 넘어간 줄 {len(orph)}곳')
            for pno, prev, short in orph:
                print(f'   {pno}쪽  …{prev.strip()[-18:]} / {short}')
            if not orph or args.dry:
                break
            nxt = os.path.join(work, f'r{it}.hwpx')
            changed = tighten(cur, nxt, orph, args.step, args.floor)
            if not changed:
                break
            touched |= changed
            cur = nxt
        if not args.dry and cur != args.src:
            # 끝까지 안 맞은 문단은 원래 자간으로 되돌린다
            pdf = os.path.join(work, 'final.pdf')
            render_pdf(cur, pdf)
            files, order = load(cur)
            secs = {n: etree.fromstring(files[n]) for n in order if SECTION.match(n)}
            left = {match(secs, o[1], o[2]) for o in find_orphans(pdf, args.short)} - {None}
            left &= touched
            if left:
                restore(args.src, cur, args.dst, left)
                print(f'되돌림: 자간으로 안 맞는 문단 {len(left)}곳')
            else:
                shutil.copy(cur, args.dst)
            print(f'저장: {args.dst}')
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == '__main__':
    sys.exit(main())
