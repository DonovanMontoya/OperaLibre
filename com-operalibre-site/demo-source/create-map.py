import json
import argparse
from datetime import datetime, timezone
from pathlib import Path

parser = argparse.ArgumentParser(description='Convert a locally forced-aligned Echogarden timeline to an OperaLibre sentence map.')
parser.add_argument('--timeline', type=Path, required=True)
parser.add_argument('--text', type=Path, required=True)
parser.add_argument('--output', type=Path, required=True)
parser.add_argument('--until', type=float, default=127.2)
args = parser.parse_args()
timeline = json.loads(args.timeline.read_text())
sentences = []
def collect(entries):
    for entry in entries:
        if entry.get('type') == 'sentence':
            sentences.append(entry)
        else:
            collect(entry.get('timeline', []))
collect(timeline)

href = '4040227324556390537_11-h-1.htm.xhtml'
fragments = []
transcript = args.text.read_text()
cursor = 0
for entry in sentences:
    text = entry['text'].strip()
    position = transcript.index(text, cursor)
    cursor = position + len(text)
    offset = len(transcript[:position].encode('utf-16-le')) // 2
    words = []
    for word in entry.get('timeline', []):
        if word.get('type') != 'word':
            continue
        start = word['startOffsetUtf16'] - offset
        length = word['endOffsetUtf16'] - word['startOffsetUtf16']
        if start >= 0 and start + length <= len(text.encode('utf-16-le')) // 2:
            words.append([round(word['startTime'], 3), round(word['endTime'], 3), start, length])
    if not text or entry['endTime'] <= entry['startTime']:
        raise ValueError('Empty or zero-duration sentence')
    fragments.append(dict(startSeconds=round(entry['startTime'], 3), endSeconds=round(entry['endTime'], 3), href=href, text=text, words=words))

fragments = [f for f in fragments if f['endSeconds'] <= args.until]
if not fragments:
    raise ValueError('No sentences within the excerpt')
for f in fragments:
    if f['startSeconds'] < 0 or f['startSeconds'] >= f['endSeconds']:
        raise ValueError('Invalid sentence timing')
sync_map = dict(version=2, precision='sentence', generator='echogarden-3.3.0-dtw-ra', generatedAt=datetime.now(timezone.utc).isoformat(), fragments=fragments)
args.output.write_text(json.dumps(sync_map, ensure_ascii=False, separators=(',', ':')) + '\n')
print(f'Generated {len(fragments)} sentence fragments and {sum(len(f["words"]) for f in fragments)} word timings.')
