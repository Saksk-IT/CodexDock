"""Exercise the offline account library on both canvas surfaces in headless Edge."""
import json
from pathlib import Path

from playwright.sync_api import sync_playwright


design = Path(__file__).resolve().parents[1] / 'docs/design'
canvas = design / 'CodexDock-画布.html'
layers = json.loads((design / '还原资料/画板图层.json').read_text('utf-8'))


def check_data():
    raw = canvas.read_text('utf-8').split('<script type="application/json" id="data">', 1)[1]
    assert json.loads(raw.split('</script>', 1)[0]) == layers
    for layout in ('pages', 'compact'):
        for name, board in layers[layout].items():
            for idx in board['l']:
                assert layers['nodes'][idx]['n'] not in ('全部标记', '筛选与排序', '应用筛选'), name
            for x, y, w, h, dest, label in board['h']:
                assert dest in layers['titles'], (name, dest, label)


def check_interaction(tab):
    tab.set_default_timeout(5000)
    tab.goto(canvas.as_uri() + '#accounts')
    tab.locator('button[data-os=w]').click()
    sheet = tab.locator('.sheet[data-os=w]')

    def click(label):
        sheet.locator(f'button[aria-label^="{label} ·"]').first.click()

    def labels(os='w'):
        return tab.locator(f'.sheet[data-os={os}] text').all_text_contents()

    def accounts():
        return [text.split('.')[0] for text in labels() if '@' in text]

    click('全部分组')
    assert sheet.locator('[data-choice]').count() == 3
    click('全部标签')
    assert sheet.locator('[data-choice]').count() == 4
    tab.keyboard.press('Escape')
    click('全部分组')
    tab.keyboard.press('End')
    tab.keyboard.press('Enter')
    assert len(accounts()) == 3
    click('非降智')
    click('全部标签')
    click('常用')
    assert accounts() == ['mika']
    click('降智')
    assert accounts() == ['remy']
    click('降智')
    click('批量选择')
    click('5 小时重置时间')
    click('最短优先')
    assert accounts() == ['remy', 'mika'] and '已选 2' in labels()
    click('更多批量操作')
    assert labels()[-2:] == ['新建任务', '删除所选']
    tab.keyboard.press('Escape')
    click('重置')
    click('批量任务')
    assert labels()[-2:] == ['新建任务', '测试记录']
    assert sheet.locator('[data-choice]').count() == 2
    tab.keyboard.press('Escape')
    click('降智')
    assert accounts() == ['alex', 'remy']
    click('more')
    tab.keyboard.press('Escape')
    assert accounts() == ['alex', 'remy']
    click('非降智')
    click('卡片视图')
    click('全选')
    assert '已选 6' in labels()
    click('取消选择')
    click('重置')
    click('下一页')
    assert accounts() == ['jo', 'evan']
    assert labels().count('Skydive') == 2
    click('列表视图')
    tab.locator('#foldBtn').click()
    tab.locator('#dark').click()
    tab.locator('button[data-os=p]').click()
    click('全部分组')
    click('备用组')
    click('非降智')
    for os in ('w', 'm'):
        assert '显示 3 / 8 个账号' in labels(os)


if __name__ == '__main__':
    check_data()
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel='msedge', headless=True, args=[
            '--no-first-run', '--disable-background-networking', '--disable-extensions'])
        tab = browser.new_page(viewport={'width': 1650, 'height': 1000}, reduced_motion='reduce')
        errors = []
        tab.on('pageerror', lambda error: errors.append(str(error)))
        check_interaction(tab)
        assert not errors, errors
        browser.close()
    print('Canvas layers, filters, selection, menus and collapsed dual view passed.')
