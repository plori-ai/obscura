import json
import sys
from pathlib import Path

from PIL import Image

cases = json.loads(Path(__file__).with_name('cases.json').read_text())
run = Path(sys.argv[1])


def metric(folder, case):
    if case['metric'] == 'near_dark_pixels':
        with Image.open(folder / '0.png') as image:
            rgb = image.convert('RGB').tobytes()
        return sum(max(pixel) < 120 for pixel in zip(rgb[::3], rgb[1::3], rgb[2::3]))
    capture = json.loads((folder / 'capture.json').read_text())
    nodes = capture['inspection']['0']
    if case['metric'] == 'label_x_px':
        return next(node['rects'][0][0] for node in nodes if node['tag'].lower() == 'b')
    return nodes[0]['rects'][0][2]


passed = True
for case in cases:
    folder = run / case['id']
    score = json.loads((folder / 'scores.json').read_text())['strict']
    chrome, obscura = (metric(folder / engine, case) for engine in ('chrome', 'obscura'))
    width_metric = case['metric'] != 'near_dark_pixels'
    reference_ok = abs(chrome - case['chrome']) <= (1 / 64 if width_metric else 0)
    metric_ok = abs(obscura - chrome) <= (1 / 64 if width_metric else chrome * 0.08)
    strict = score['passed']
    correct = reference_ok and metric_ok and (case['id'].endswith('no-synthesis') or strict)
    print(f"{case['id']} {case['metric']} {chrome:g} {obscura:g} "
          f"{score['worst']['ssim']:.6f} {score['worst']['changed']:.4%} "
          f"{'PASS' if correct else 'FAIL'}")
    passed &= correct
sys.exit(0 if passed else 1)
