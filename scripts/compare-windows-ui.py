"""Compare Windows UI fixtures to PNGs exported from the checked-in design canvas.
Run scripts/test-windows-headless.ps1 -Mode Screens first. Requires Pillow.
Use --design target/ui-design --export-missing to cache absent references
with Playwright and headless Edge. Keep the cache specific to one canvas revision.
Use --evidence with saved test logs to attach the sanitized results.
The output is local. Never include screenshots of a real user's desktop or data.
"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from PIL import Image, ImageChops, ImageStat
import argparse
import json
import re
import shutil

# Design component bounds in physical pixels at 96 DPI. The system shell outside
# the component has no counterpart on a private desktop.
BARS = {
    'bars': ('main-open362', (694,378,1090,740)),
    'barsIdle': ('pair-active', (824,752,1030,800)),
    'barsUnit0': ('menu0', (755,456,1019,740)),
    'barsUnit1': ('menu1', (865,456,1129,740)),
    'barsQuota': ('pair-quota', (824,752,1030,800)),
    'barsMini': ('trayMini', (972,752,1032,800)),
    'barsStale': ('stale', (731,540,1119,740)),
    'barsEmpty': ('trayEmpty', (826,609,1192,740)),
    'barsEmptyIdle': ('trayIdle', (1055,752,1085,800)),
    'barsWaiting': ('waiting', (731,562,1119,740)),
    'barsOther': ('other-open185', (785,555,1181,740)),
    'barsAll': ('both-open408', (694,332,1090,740)),
    'barsNext': ('next-open231', (694,509,1090,740)),
    'barsPrivate': ('main-private362', (694,378,1090,740)),
    'barsPrivate1': ('other-private185', (785,555,1181,740)),
    'barsPrivateAll': ('both-private408', (694,332,1090,740)),
    'barsPrivateNext': ('next-private231', (694,509,1090,740)),
    'barsTray': ('trayCard', (917,565,1148,740)),
    'barsTip': ('trayTip', (839,673,1091,741)),
    'barsTip1': ('trayTip1', (868,673,1120,741)),
    'barsTight0': ('tight0', (926,752,1030,800)),
    'barsTight1': ('tight1', (926,752,1030,800)),
}
SPEC = {'specs', 'style', 'behavior'}
SIZES = {'':(1280,800), '-125':(1600,1000), '-150':(1920,1200),
         '-small':(940,615), '-wide':(1920,1080)}
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--design', type=Path, required=True)
parser.add_argument('--export-missing', action='store_true',
                    help='Capture missing 1x Windows references in headless Edge')
parser.add_argument('--raw', type=Path, default=Path('target/ui-headless/raw'))
parser.add_argument('--out', type=Path, default=Path('target/ui-review'))
parser.add_argument('--evidence', type=Path, nargs='*', default=[],
                    help='Saved independent desktop test logs. Only allowlisted results are included.')
opts = parser.parse_args()
out = opts.out
for name in ('design','native'):
    (out/name).mkdir(exist_ok=True, parents=True)
data = json.loads(Path('docs/design/还原资料/画板图层.json').read_text('utf8'))
boards = [(g,k) for g,x in data['groups'].items() for k in x if 'w'+k in data['pages']]


def export_missing():
    missing = [(key, dark, opts.design / (key + ('-dark' if dark else '') + '.png'))
               for _, key in boards for dark in (False, True)
               if not (dark and key in SPEC)]
    missing = [job for job in missing if not job[2].exists()]
    if not missing:
        return
    from playwright.sync_api import sync_playwright
    source = Path('docs/design/CodexDock-画布.html').resolve().as_uri()
    opts.design.mkdir(exist_ok=True, parents=True)
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel='msedge', headless=True, args=[
            '--no-first-run', '--disable-background-networking', '--disable-extensions'])
        for key, dark, dest in missing:
            # Use a fresh context so taskbar hover, navigation and tour state
            # from the last capture cannot change the next board.
            tab = browser.new_page(viewport={'width': 1840, 'height': 1080},
                                   device_scale_factor=1, reduced_motion='reduce')
            tab.goto(source + '#' + key)
            tab.locator('button[data-os=w]').click()
            if key.startswith('bars') and tab.locator('#barsZoom').inner_text() == '完整桌面':
                tab.locator('#barsZoom').click()
            tab.keyboard.press('1')
            if dark:
                tab.locator('#dark').click()
            tab.mouse.move(1, 1)
            tab.evaluate('document.fonts.ready')
            board = tab.locator('.sheet[data-os=w]')
            box = board.bounding_box()
            if not box or (box['width'], box['height']) != SIZES['']:
                raise ValueError('Unexpected canvas size / ' + key)
            dest.write_bytes(board.screenshot(animations='disabled'))
            tab.close()
        browser.close()


if opts.export_missing:
    export_missing()


def native(path, size, bar=None, dark=False):
    raw = path.read_bytes()
    if bar:
        size = (1120,768)
    if len(raw) != size[0]*size[1]*4:
        raise ValueError(f'{path.name} unexpected raw size')
    if not bar:
        return Image.frombytes('RGB', size, raw, 'raw', 'BGRX')
    name, (x,y,r,b) = BARS[bar]
    width, height = r-x,b-y
    if name.startswith(('pair-', 'tight')):
        # The taskbar uses premultiplied BGRA. Preserve actual slot dimensions.
        width, height = (196 if name.startswith('pair-') else 98), 40
        layer = Image.frombytes('RGBa', size, raw, 'raw', 'BGRa').crop((0,0,width,height))
        bg = Image.new('RGB', layer.size, '#202734' if dark else '#e2ecf8')
        layer = layer.convert('RGBA')
        bg.paste(layer,(0,0),layer)
        return bg
    if name=='stale':
        width=396
    return Image.frombytes('RGB',size,raw,'raw','BGRX').crop((0,0,width,height))


def dimensions(img):
    return ' × '.join(map(str,img.size))


def expected_panel(page):
    if 'overlay' in page:
        for idx in page['l'][page['overlay']:]:
            n=data['nodes'][idx]
            if n['k']=='r' and n.get('c')=='#FFFFFF' and n['w']>100 and n['h']>50:
                return tuple(round(n[k]) for k in ('x','y','w','h'))


def measured_panel(image,dark):
    # Large unbroken regions of dialog paper on the dimmed surface.
    # Use projection thresholds to ignore anti-aliased edges and foreground text.
    rgb=(29,39,54) if dark else (255,255,255)
    r,g,b=ImageChops.difference(image,Image.new('RGB',image.size,rgb)).split()
    diff=ImageChops.lighter(r, ImageChops.lighter(g,b))
    mask=diff.point([255]+[0]*255)
    def extent(size):
        row=mask.resize(size,Image.Resampling.BOX).tobytes()
        threshold=max(row)*0.32
        if max(row)<30:
            return
        positions=[i for i,v in enumerate(row) if v>threshold]
        return min(positions), max(positions)+1
    x=extent((image.width,1))
    y=extent((1,image.height))
    if x and y:
        return (x[0],y[0],x[1]-x[0],y[1]-y[0])


def delta(a,b):
    d=ImageChops.difference(a,b)
    return round(sum(ImageStat.Stat(d).mean)/3,2)


def measure(row,design,real,page):
    if design.size!=real.size:
        row['sizeNote']='仅比共同区域，未拉伸原图'
        w,h=min(design.width,real.width),min(design.height,real.height)
        def center(img):
            x,y=(img.width-w)//2,(img.height-h)//2
            return img.crop((x,y,x+w,y+h))
        design,real=center(design),center(real)
    row['mae']=delta(design,real)
    if row['key'] not in BARS:
        target=expected_panel(page)
        if target:
            row['target']=target
            x,y,w,h=target
            box=(x,y,x+w,y+h)
            if not page.get('menu'):
                found=measured_panel(real,row['dark'])
                row['panel']=found
                if found:
                    row['drift']=max(abs(a-b) for a,b in zip(found,target))
            design,real=design.crop(box),real.crop(box)
    row['focus']=delta(design,real)
    # A separate low-frequency comparison highlights changed blocks without
    # counting every antialiased glyph edge as the same kind of difference.
    size=(max(1,design.width//8), max(1,design.height//8))
    a,b=[im.resize(size, Image.Resampling.BOX) for im in (design,real)]
    row['layout']=delta(a,b)
    cells={}
    for i,v in enumerate(['上','中','下']):
        for j,u in enumerate(['左','中','右']):
            bounds=(j*size[0]//3,i*size[1]//3,(j+1)*size[0]//3,(i+1)*size[1]//3)
            cells[v+u]=delta(a.crop(bounds), b.crop(bounds))
    row['cells']=cells


def check(job):
    group,key,dark,scale=job
    suffix='-dark' if dark else ''
    code=key+suffix
    name=code+scale
    row=dict(group=group,key=key,name=name,title=data['titles'][key],dark=dark,scale=scale)
    page=data['pages']['w'+key]
    bar=key in BARS
    row['kind']='规范' if key in SPEC else '任务栏' if bar else '菜单' if page.get('menu') else '弹窗' if 'overlay' in page else '页面'
    src=opts.design/(code+'.png')
    if src.exists():
        design=Image.open(src).convert('RGB')
        ref=out/'design'/src.name
        if not scale:
            if bar:
                design=design.crop(BARS[key][1])
                design.save(ref)
            else:
                shutil.copyfile(src,ref)
        row['ref']=ref.relative_to(out).as_posix()
        row['dw']=dimensions(design)
    if key in SPEC:
        return row
    path=opts.raw/(('session-'+BARS[key][0]+suffix if bar else 'review-'+name)+'.bgra')
    if not path.exists():
        return row
    image=native(path,SIZES[scale],key if bar else None,dark)
    dest=out/'native'/(name+'.png')
    image.save(dest, compress_level=2)
    row['img']=dest.relative_to(out).as_posix()
    row['wh']=dimensions(image)
    if 'ref' in row:
        if scale in ('-wide','-small'):
            row['sizeNote']='自适应窗口，保留实际比例，单独检查文字和换行'
        else:
            measure(row,design,image.resize(design.size, Image.Resampling.LANCZOS) if scale else image,page)
    return row



# Extended states have no one-to-one board. The parent is context only.
EXTRA = {
    'account-test': ('compose', '从账号库发起测智'),
    'library-test': ('compose', '批量测智 · 选中账号'),
    'library-confirm': ('confirmtest', '批量测智 · 确认发送范围'),
    'library-edit': ('compose', '批量测智 · 提示词与模型设置'),
    'library-empty': ('accounts', '尚未添加账号'),
    'library-empty-menu': ('library-menu', '空库 · 批量任务菜单'),
    'quality-selected': ('gridacct', '卡片 · 全选当前筛选结果'),
    'quality-selected-menu': ('library-selected-menu', '卡片 · 所选账号操作'),
    'groups-empty': ('filters', '空库 · 暂无分组'),
    'tags-empty': ('filter-tags', '空库 · 暂无标签'),
    'rate-menu': ('pref', '后台刷新 · 选择间隔'),
    'rate-input': ('pref', '后台刷新 · 自定义间隔'),
    'unit-maintenance': ('unit0_edit', '编辑实例 · 维护操作'),
    'local-tools': ('unit0_recent', '最近会话 · 筛选和恢复'),
    'compose-full': ('compose', '批量测智 · 完整选项'),
    'wake-full': ('wake', '提前唤醒 · 完整选项'),
    'compare-page2': ('compare', '预览 · 下一页'),
    'all-results': ('compare', '测智 · 全部结果列表'),
    'pending-results': ('compare', '测智 · 等待、失败与已回复'),
    'dialogue-log': ('log', '会话记录 · 当前实例恢复日志'),
    'history-summary': ('log', '批次恢复 · 汇总'),
    'network-error': ('network', '代理检测 · 错误'),
    'unit0_recovery_empty': ('unit0_recovery', '实例恢复 · 空状态'),
    'rail_unit0_recovery_empty': ('rail_unit0_recovery', '折叠侧栏 · 实例恢复空状态'),
    'recovery-folded': ('recover', '会话恢复 · 折叠'),
    'session-filter': ('sessions', '会话筛选'),
    'session-preview': ('check', '会话预览'),
    'sessions-private': ('sessions', '会话隐私模式'),
    'sessions-selected': ('sessions', '会话多选'),
    'switch1': ('switch', '实例 02 · 切换账号'),
    'usage-filter': ('usage', '用量筛选'),
}
for i in range(3):
    parent = f'unit{i}_switch'
    for mode, label in [('sort','排序选项'), ('expanded','显示暂不可用账号')]:
        EXTRA[parent+'_'+mode] = (parent, f'实例 {i+1:02} · {label}')
for k, parent in [('acct0','acct0_more'), ('menu2','menu2')]:
    for mode, label in [('hover','悬停'), ('press','按下'), ('warning','危险操作')]:
        if k == 'acct0' and mode == 'warning':
            continue
        EXTRA[k+'-'+mode] = (parent, ('账号菜单' if k=='acct0' else '实例菜单') + ' · ' + label)


def supplemental(rows):
    originals = {r['name']: r for r in rows}
    for k, (parent, title) in EXTRA.items():
        for dark in (False, True):
            suffix = '-dark' if dark else ''
            name = k+suffix
            context = originals.get(parent+suffix, {})
            row = dict(group='扩展操作', key=k, name=name, title=title, scale='', dark=dark,
                       kind='扩展', context=parent)
            if 'ref' in context:
                row.update(ref=context['ref'], dw=context['dw'])
            src = opts.raw/('review-'+name+'.bgra')
            if src.exists():
                image = native(src, SIZES[''])
                dest = out/'native'/(name+'.png')
                image.save(dest, compress_level=2)
                row.update(img=dest.relative_to(out).as_posix(), wh=dimensions(image))
            rows.append(row)


def evidence(logs):
    # Raw test output contains local paths and may contain fixture data. Export
    # only numeric summaries and descriptions for named, successful cases.
    cases = {
        'Screens': ('原生界面、模型下拉、会话浮层和菜单', [
            'tests::native_window_and_controls', 'tests::review::review_workbench',
            'taskbar::quota::flyout::tests::renders_to_native_strip_and_maps_rows_to_original_thread_even_in_all_view']),
        'Tray': ('隐藏主窗口、托盘菜单、定时刷新和退出', [
            'app::qa::tray_keeps_quota_timer_until_explicit_exit']),
        'Recovery': ('隔离实例换号及单次续跑', [
            'app::qa::automatic_switch_resumes_once_with_the_verified_account']),
        'WebViews': ('本地授权回调、代理与隔离的 HTML 和 SVG 回放', [
            'auth::browser::tests::isolated_webview_and_callback',
            'auth::browser::tests::webview_sends_https_to_login_proxy',
            'preview::renderer::tests::pelican_preview_renders_isolated_html_and_replays_svg']),
        'Preview': ('隔离 EXE 启动和再次打开同一窗口', [
            'tests::review::review_isolated_executable']),
    }
    passed = {}
    for path in logs:
        output = path.read_text('utf-8-sig')
        sections = re.split(r'^Independent desktop verified / (\w+)\s*$', output, flags=re.M)
        if len(sections) < 3:
            raise ValueError('Expected a test run on a private desktop')
        for mode, log in zip(sections[1::2], sections[2::2]):
            runs = re.findall(r'^test result: ok\. (\d+) passed; 0 failed; (\d+) ignored;', log, re.M)
            if not runs or 'test result: FAILED' in log or 'error[' in log:
                raise ValueError('Incomplete or failed test run / ' + mode)
            if mode == 'Suite':
                if '本机测试通过' not in log or 'headless_tray_boundary_shows_two_native_slots_without_activation ... ok' not in log:
                    raise ValueError('Missing suite completion or private taskbar test')
                count, ignored = map(sum, zip(*[(int(a), int(b)) for a, b in runs]))
                passed[mode] = (f'项目测试脚本通过。Rust 测试通过 {count} 项，默认跳过 {ignored} 项。'
                                '其中包含任务栏边界、轮换和无可用空间时的托盘切换。下方单独列出的专项测试可能与主测试集重叠。')
            else:
                label, names = cases[mode]
                if not all(f'test {name} ... ok' in log for name in names):
                    raise ValueError('Missing case / ' + mode)
                size = re.search(r'UI preview (\d+) x (\d+) @ (\d+) DPI', log)
                if size:
                    w, h, dpi = size.groups()
                    label += f'（{w} × {h}，{dpi} DPI）'
                passed[mode] = label + '通过。'
    return ''.join(f'<li>{text}</li>' for text in passed.values()) or '<li>没有附加测试记录。</li>'


jobs=[]
for g,k in boards:
    for dark in (False,True):
        suffix='-dark' if dark else ''
        if dark and k in SPEC and not (opts.design/(k+suffix+'.png')).exists():
            continue
        for scale in SIZES:
            if not scale or (opts.raw/('review-'+k+suffix+scale+'.bgra')).exists():
                jobs.append((g,k,dark,scale))
with ThreadPoolExecutor(max_workers=4) as pool:
    result=list(pool.map(check,jobs))
supplemental(result)
payload=json.dumps(result,ensure_ascii=False,indent=1)
(out/'review.json').write_text(payload,'utf8')
template=Path(__file__).with_name('windows-review.html').read_text('utf8')
template=template.replace('__CHECKS__',evidence(opts.evidence))
(out/'index.html').write_text(template.replace('__ROWS__',payload.replace('<', r'\u003c')), 'utf8')
print('Missing source', [r['name'] for r in result if not r.get('ref')])
print('Missing capture', [r['name'] for r in result if not r.get('img') and r['key'] not in SPEC])
for name in ('layout','drift'):
    print(name,[(r['name'], r.get(name)) for r in sorted(result,key=lambda r:-r.get(name,0)) if not r['dark']][:10])
