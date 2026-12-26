// Checks what canvases do against what the standard says. It logs whatever is wrong, and then how much is right.
let good = 0;
const bad = [];
const is = (name, got, want) => { const [a, b] = [got, want].map((v) => typeof v === 'string' ? v : JSON.stringify(v)); if (a === b) good++; else bad.push(`${name}: ${a} instead of ${b}`); };
const throws = (name, work, want) => { try { work(); bad.push(`${name}: nothing thrown`); } catch (e) { is(name, e.name, want); } };
const near = (name, got, want, by = 2) => { if (got.length === want.length && got.every((v, i) => Math.abs(v - want[i]) <= by)) good++; else bad.push(`${name}: ${got} instead of ${want}`); };
const fresh = (w = 100, h = 60) => { const el = document.createElement('canvas'); el.width = w; el.height = h; return el.getContext('2d'); };
const at = (x, a, b) => [...x.getImageData(a, b, 1, 1).data];
let x = fresh();
is('same context', x.canvas.getContext('2d') === x, true); is('webgl', x.canvas.getContext('webgl'), null);
is('instance', x instanceof CanvasRenderingContext2D, true);
is('tag', Object.prototype.toString.call(x), '[object CanvasRenderingContext2D]');
// colors
for (const [set, get] of [['red', '#ff0000'], ['#abc', '#aabbcc'], ['rgba(1,2,3,.5)', 'rgba(1, 2, 3, 0.5)'], ['hsl(120,100%,50%)', '#00ff00'], ['transparent', 'rgba(0, 0, 0, 0)'], ['rgb(10 20 30 / 25%)', 'rgba(10, 20, 30, 0.25)'], ['  blue ', '#0000ff']]) { x.fillStyle = set; is(`color ${set}`, x.fillStyle, get); }
x.fillStyle = 'red'; x.fillStyle = 'nonsense'; x.fillStyle = ''; x.fillStyle = null;
is('bad colors', x.fillStyle, '#ff0000');
// numbers and words
x.lineWidth = 5; x.lineWidth = 0; x.lineWidth = -1; x.lineWidth = NaN; x.lineWidth = Infinity;
is('lineWidth', x.lineWidth, 5); x.lineWidth = '3'; is('lineWidth text', x.lineWidth, 3);
x.globalAlpha = .5; x.globalAlpha = 2; is('alpha', x.globalAlpha, .5); x.lineCap = 'round'; x.lineCap = 'odd';
is('cap', x.lineCap, 'round');
x.globalCompositeOperation = 'xor'; x.globalCompositeOperation = 'no';
is('mix', x.globalCompositeOperation, 'xor');
x.font = 'bold 20px/2 Arial, sans-serif'; is('font', x.font, 'bold 20px Arial, sans-serif');
x.font = 'nothing'; is('bad font', x.font, 'bold 20px Arial, sans-serif'); x.font = '12pt serif';
is('pt', x.font, '16px serif');
x.setLineDash([1, 2, 3]); is('dash', x.getLineDash(), [1, 2, 3, 1, 2, 3]); x.setLineDash([1, -1]);
is('bad dash', x.getLineDash().length, 6);
// save and restore
x = fresh(); x.fillStyle = 'red'; x.save(); x.fillStyle = 'blue'; x.translate(5, 5); x.save(); x.restore();
is('kept', x.fillStyle, '#0000ff'); x.restore(); x.restore(); is('restored', x.fillStyle, '#ff0000');
is('matrix', x.getTransform().e, 0);
x.fillRect(0, 0, 1, 1); is('red again', at(x, 0, 0), [255, 0, 0, 255]);
// size
x.canvas.width = 100; is('emptied', at(x, 0, 0), [0, 0, 0, 0]); is('look is new', x.fillStyle, '#000000');
x.fillRect(0, 0, 9, 9); x.canvas.setAttribute('height', '60'); is('by attribute', at(x, 0, 0)[3], 0);
is('usual size', [document.createElement('canvas').width, document.createElement('canvas').height], [300, 150]);
// shapes
x = fresh(); x.fillStyle = '#0f0'; x.fillRect(10, 10, 20, 20); is('in', at(x, 10, 10), [0, 255, 0, 255]);
is('out', at(x, 30, 30), [0, 0, 0, 0]); x.clearRect(15, 15, 5, 5); is('cleared', at(x, 17, 17), [0, 0, 0, 0]);
x.fillRect(50, 50, -10, -10); is('backwards', at(x, 45, 45), [0, 255, 0, 255]);
x = fresh(); x.arc(30, 30, 20, 0, Math.PI * 2); x.fill();
is('circle', [at(x, 30, 12)[3], at(x, 12, 12)[3]], [255, 0]);
x = fresh(); x.arc(30, 30, 20, 0, Math.PI * 2, true); x.fill(); is('circle back', at(x, 30, 12)[3], 255);
x = fresh(); x.arc(30, 30, 20, 0, Math.PI); x.fill();
is('lower half', [at(x, 30, 20)[3], at(x, 30, 40)[3]], [0, 255]);
x = fresh(); x.arc(30, 30, 20, 0, Math.PI, true); x.fill();
is('upper half', [at(x, 30, 20)[3], at(x, 30, 40)[3]], [255, 0]);
x = fresh(); x.arc(30, 30, 20, 1, 1); x.lineWidth = 9; x.stroke(); is('no arc', at(x, 30, 12)[3], 0);
throws('radius', () => x.arc(0, 0, -1, 0, 1), 'IndexSizeError');
x = fresh(); x.ellipse(50, 30, 40, 10, 0, 0, 7); x.fill();
is('ellipse', [at(x, 15, 30)[3], at(x, 50, 12)[3]], [255, 0]);
x = fresh(); x.moveTo(10, 10); x.arcTo(50, 10, 50, 50, 20); x.lineTo(50, 50); x.lineWidth = 4; x.stroke();
is('arcTo', [at(x, 20, 10)[3], at(x, 49, 11)[3], at(x, 50, 40)[3]], [255, 0, 255]);
x = fresh(); x.roundRect(0, 0, 40, 40, 15); x.fill();
is('roundRect', [at(x, 1, 1)[3], at(x, 20, 1)[3]], [0, 255]);
throws('radii', () => x.roundRect(0, 0, 1, 1, [1, 2, 3, 4, 5]), 'RangeError');
x = fresh(); x.rect(0, 0, 40, 40); x.rect(10, 10, 20, 20); x.fill('evenodd');
is('evenodd', [at(x, 5, 5)[3], at(x, 20, 20)[3]], [255, 0]);
is('inside', [x.isPointInPath(5, 5), x.isPointInPath(20, 20), x.isPointInPath(20, 20, 'evenodd'), x.isPointInPath(50, 50)], [true, true, false, false]);
x.lineWidth = 6; is('on line', [x.isPointInStroke(1, 20), x.isPointInStroke(5, 20)], [true, false]);
x = fresh(); const star = new Path2D('M10 10 h30 v30 h-30 z'); x.fill(star);
is('path text', [at(x, 20, 20)[3], at(x, 45, 20)[3]], [255, 0]); x.translate(50, 0);
is('path moves', [x.isPointInPath(star, 20, 20), x.isPointInPath(star, 70, 20)], [false, true]);
const two = new Path2D(star); two.addPath(star, new DOMMatrix([1, 0, 0, 1, 40, 0])); x = fresh(); x.fill(two);
is('addPath', [at(x, 20, 20)[3], at(x, 60, 20)[3]], [255, 255]);
x = fresh(); x.lineTo(5, 5); x.lineTo(NaN, 5); x.lineTo(50, 5); x.lineWidth = 4; x.stroke();
is('not a number', at(x, 30, 5)[3], 255);
// strokes
x = fresh(); x.scale(1, 5); x.lineWidth = 2; x.beginPath(); x.moveTo(0, 5); x.lineTo(50, 5); x.stroke();
is('wide line', [at(x, 20, 21)[3], at(x, 20, 29)[3], at(x, 20, 31)[3]], [255, 255, 0]);
x = fresh(); x.setLineDash([10, 10]); x.lineWidth = 4; x.moveTo(0, 10); x.lineTo(90, 10); x.stroke();
is('dashes', [at(x, 5, 10)[3], at(x, 15, 10)[3], at(x, 25, 10)[3]], [255, 0, 255]);
// mixing
const mix = (name, alpha = 1) => { const x = fresh(); x.fillStyle = 'red'; x.fillRect(0, 0, 40, 40); x.globalCompositeOperation = name; x.globalAlpha = alpha; x.fillStyle = 'blue'; x.fillRect(20, 20, 40, 40); return [at(x, 10, 10), at(x, 30, 30), at(x, 50, 50)].map((p) => p[3] ? p.slice(0, 3).map((v) => v > 127 ? 1 : 0).join('') : '-').join(' '); };
for (const [name, want] of Object.entries({ 'source-over': '100 001 001', 'source-in': '- 001 -', 'source-out': '- - 001', 'source-atop': '100 001 -', 'destination-over': '100 100 001', 'destination-in': '- 100 -', 'destination-out': '100 - -', 'destination-atop': '- 100 001', copy: '- 001 001', xor: '100 - 001', lighter: '100 101 001', multiply: '100 000 001' })) is(name, mix(name), want);
x = fresh(); x.fillStyle = 'rgba(255,0,0,.5)'; x.fillRect(0, 0, 9, 9);
near('half', at(x, 2, 2), [255, 0, 0, 128]);
// gradients and patterns
x = fresh(); let g = x.createLinearGradient(0, 0, 100, 0); g.addColorStop(0, 'black');
g.addColorStop(1, 'white'); x.fillStyle = g; x.fillRect(0, 0, 100, 60);
near('gradient', at(x, 50, 5), [128, 128, 128, 255], 3); is('style', x.fillStyle === g, true);
throws('stop', () => g.addColorStop(2, 'red'), 'IndexSizeError');
throws('stop color', () => g.addColorStop(0, 'reddish'), 'SyntaxError');
throws('strange', () => x.createLinearGradient(0, 0, NaN, 1), 'TypeError');
x = fresh(); g = x.createRadialGradient(50, 30, 0, 50, 30, 30); g.addColorStop(0, 'red');
g.addColorStop(1, 'blue'); x.fillStyle = g; x.fillRect(0, 0, 100, 60);
near('radial', at(x, 50, 30), [255, 0, 0, 255], 12); near('radial end', at(x, 5, 5), [0, 0, 255, 255]);
const tile = fresh(10, 10); tile.fillStyle = 'red'; tile.fillRect(0, 0, 5, 10); x = fresh();
x.fillStyle = x.createPattern(tile.canvas, 'repeat'); x.fillRect(0, 0, 100, 60);
is('pattern', [at(x, 2, 2)[0], at(x, 7, 2)[3], at(x, 52, 32)[0]], [255, 0, 255]);
x = fresh(); x.fillStyle = x.createPattern(tile.canvas, 'repeat-x'); x.fillRect(0, 0, 100, 60);
is('repeat-x', [at(x, 52, 2)[0], at(x, 52, 32)[3]], [255, 0]);
throws('repetition', () => x.createPattern(tile.canvas, 'often'), 'SyntaxError');
// clip
x = fresh(); x.save(); x.beginPath(); x.rect(0, 0, 20, 20); x.clip(); x.beginPath(); x.rect(10, 10, 30, 30);
x.clip(); x.fillRect(0, 0, 100, 60); x.restore();
is('clip', [at(x, 5, 5)[3], at(x, 15, 15)[3], at(x, 25, 25)[3]], [0, 255, 0]); x.fillRect(50, 50, 5, 5);
is('no clip', at(x, 52, 52)[3], 255);
// pictures
x = fresh(); x.drawImage(tile.canvas, 20, 20);
is('drawImage', [at(x, 22, 22)[0], at(x, 27, 22)[3]], [255, 0]);
x.drawImage(tile.canvas, 0, 0, 5, 10, 50, 0, 40, 40);
is('cut', [at(x, 88, 38), at(x, 52, 2)], [[255, 0, 0, 255], [255, 0, 0, 255]]);
throws('nothing to draw', () => x.drawImage({}, 0, 0), 'TypeError');
throws('null', () => x.drawImage(null, 0, 0), 'TypeError');
x = fresh(); x.fillStyle = 'red'; x.fillRect(0, 0, 10, 10); x.drawImage(x.canvas, 20, 0);
is('itself', [at(x, 25, 5)[0], at(x, 5, 5)[0], at(x, 15, 5)[3]], [255, 255, 0]);
// pixels
x = fresh(); let d = x.createImageData(2, 2);
is('ImageData', [d.width, d.height, d.data.length, d.data.constructor.name], [2, 2, 16, 'Uint8ClampedArray']);
d.data.set([1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 9, 9, 9, 0]); x.putImageData(d, 3, 3);
is('put', [at(x, 3, 3), at(x, 4, 3), at(x, 3, 4), at(x, 4, 4)], [[1, 2, 3, 255], [4, 5, 6, 255], [7, 8, 9, 255], [0, 0, 0, 0]]);
x.putImageData(d, 20, 20, 1, 0, 1, 1);
is('put a part', [at(x, 20, 20)[3], at(x, 21, 20)[3], at(x, 20, 21)[3]], [0, 255, 0]);
is('outside', [...x.getImageData(-1, -1, 1, 1).data], [0, 0, 0, 0]);
throws('no pixels', () => x.getImageData(0, 0, 0, 1), 'IndexSizeError');
is('new ImageData', [new ImageData(new Uint8ClampedArray(16), 2).height, new ImageData(3, 4).data.length], [2, 48]);
throws('wrong size', () => new ImageData(new Uint8ClampedArray(15), 2), 'InvalidStateError');
// matrices
const m = new DOMMatrix([2, 0, 0, 2, 10, 20]);
is('point', (({ x, y }) => [x, y])(m.transformPoint({ x: 1, y: 1 })), [12, 22]);
is('inverse', m.multiply(m.inverse()).isIdentity, true);
is('text', String(new DOMMatrix().translate(1, 2)), 'matrix(1, 0, 0, 1, 1, 2)');
x = fresh(); x.rotate(Math.PI / 2); near('rotate', [x.getTransform().a, x.getTransform().b], [0, 1], 1e-9);
x.setTransform(1, 2, 3, 4, 5, 6); is('setTransform', String(x.getTransform()), 'matrix(1, 2, 3, 4, 5, 6)');
x.setTransform({ a: 3 }); is('from object', x.getTransform().a, 3); x.resetTransform();
is('reset', x.getTransform().isIdentity, true);
// text
x = fresh(); is('measure', x.measureText('hello').width, 40); is('wide', x.measureText('漢字').width, 32);
is('empty', x.measureText('').width, 0); x.scale(2, 2);
is('measure scaled', x.measureText('hello').width, 20);
// files
x = fresh(4, 4); is('data', x.canvas.toDataURL().slice(0, 22), 'data:image/png;base64,');
is('jpeg', x.canvas.toDataURL('image/jpeg', .5).slice(0, 23), 'data:image/jpeg;base64,');
is('other kind', x.canvas.toDataURL('image/bmp').slice(0, 15), 'data:image/png;');
is('empty', fresh(0, 5).canvas.toDataURL(), 'data:,');
is('alpha false', at(Object.assign(document.createElement('canvas')).getContext('2d', { alpha: false }), 1, 1), [0, 0, 0, 255]);
const off = new OffscreenCanvas(20, 10); const o = off.getContext('2d'); o.fillStyle = 'red';
o.fillRect(0, 0, 20, 10); const bitmap = off.transferToImageBitmap();
is('bitmap', [bitmap.width, bitmap.height, at(o, 1, 1)[3]], [20, 10, 0]); x = fresh();
x.drawImage(bitmap, 0, 0); is('draw bitmap', at(x, 5, 5)[0], 255);
(async () => {
  const blob = await new Promise((done) => x.canvas.toBlob(done));
  is('blob', [blob.type, blob.size > 50], ['image/png', true]);
  const again = await createImageBitmap(blob); is('from blob', [again.width, again.height], [100, 60]);
  const y = fresh(); y.drawImage(again, 0, 0); is('through a file', at(y, 5, 5), [255, 0, 0, 255]);
  const part = await createImageBitmap(x.canvas, 0, 0, 20, 10, { resizeWidth: 40 });
  is('resized', [part.width, part.height], [40, 20]);
  const img = new Image(); img.src = x.canvas.toDataURL();
  await new Promise((done) => { img.onload = done; }); is('img', [img.width, img.naturalHeight], [100, 60]);
  const z = fresh(); z.drawImage(img, 0, 0); is('from img', at(z, 5, 5), [255, 0, 0, 255]);
  const url = URL.createObjectURL(blob), second = new Image(); second.src = url;
  await new Promise((done) => { second.onload = done; }); is('blob address', second.naturalWidth, 100);
  const wrong = new Image(); wrong.src = 'data:image/avif;base64,AAAA';
  is('wrong picture', await new Promise((done) => { wrong.onload = () => done('load'); wrong.onerror = () => done('error'); }), 'error');
  await createImageBitmap(new Blob(['no'])).catch((e) => is('no bitmap', e.name, 'InvalidStateError'));
  const svg = new Image();
  svg.src = 'data:image/svg+xml,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="30" height="20"><rect width="30" height="20" fill="lime"/></svg>');
  await svg.decode(); await new Promise((done) => svg.complete ? done() : svg.onload = done);
  const s = fresh(); s.drawImage(svg, 0, 0); is('svg', [svg.width, at(s, 5, 5)], [30, [0, 255, 0, 255]]);
  const w = new Worker(URL.createObjectURL(new Blob([`const c = new OffscreenCanvas(9, 9), x = c.getContext('2d'); x.fillStyle = 'lime'; x.fillRect(0, 0, 9, 9); postMessage([...x.getImageData(1, 1, 1, 1).data])`])));
  is('worker', await new Promise((done) => { w.onmessage = (e) => done(e.data); w.onerror = (e) => done(e.message); }), [0, 255, 0, 255]);
  bad.forEach((text) => console.log(text));
  console.log(good, 'good');
})().catch((e) => console.log('failed', e.name, e.message, e.stack, good, bad.join('\n')));
