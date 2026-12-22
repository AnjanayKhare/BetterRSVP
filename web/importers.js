// Thin browser interop module for PDF (pdf.js), EPUB (JSZip), TXT, Wake Lock, and Haptics.
const PDF_WORKER_URL =
  'https://cdnjs.cloudflare.com/ajax/libs/pdf.js/3.11.174/pdf.worker.min.js';

if (window.pdfjsLib) {
  window.pdfjsLib.GlobalWorkerOptions.workerSrc = PDF_WORKER_URL;
}

let wakeLockSentinel = null;

export async function setWakeLock(on) {
  try {
    if (on && navigator.wakeLock) {
      wakeLockSentinel = await navigator.wakeLock.request('screen');
    } else if (wakeLockSentinel) {
      await wakeLockSentinel.release();
      wakeLockSentinel = null;
    }
  } catch {
    // Ignore unsupported or denied wake lock requests.
  }
}

export function vibrate(ms) {
  try {
    if (navigator.vibrate) navigator.vibrate(ms);
  } catch {
    // Ignore unsupported vibration API.
  }
}

export async function importDocument(file, onStatus) {
  const name = file.name.toLowerCase();
  if (name.endsWith('.pdf')) {
    return await readPdf(file, onStatus);
  }
  if (name.endsWith('.epub')) {
    return await readEpub(file, onStatus);
  }
  return {
    parts: [{ label: 'Start', pg: null, text: await file.text() }],
    pdf_pages: 0,
  };
}

async function readPdf(file, onStatus) {
  const pdf = await window.pdfjsLib.getDocument({
    data: await file.arrayBuffer(),
  }).promise;

  const pages = [];
  for (let i = 1; i <= pdf.numPages; i++) {
    onStatus(`Page ${i} / ${pdf.numPages}`);
    const content = await (await pdf.getPage(i)).getTextContent();
    const rows = {};

    for (const item of content.items) {
      if (!item.str.trim()) continue;
      const y = Math.round(item.transform[5] / 3);
      (rows[y] = rows[y] || []).push([item.transform[4], item.str]);
    }

    const ys = Object.keys(rows)
      .map(Number)
      .sort((a, b) => b - a);
    const gaps = ys
      .slice(1)
      .map((y, idx) => ys[idx] - y)
      .sort((a, b) => a - b);
    const medianGap = gaps.length ? gaps[gaps.length >> 1] : 0;
    const lines = ys.map((y) => rows[y].sort((a, b) => a[0] - b[0]));
    const minX = lines.length ? Math.min(...lines.map((r) => r[0][0])) : 0;

    pages.push(
      lines.map((row, j) => ({
        s: row
          .map((item) => item[1])
          .join(' ')
          .replace(/\s+/g, ' ')
          .trim(),
        b:
          (j > 0 && medianGap > 0 && ys[j - 1] - ys[j] > medianGap * 1.45) ||
          row[0][0] - minX > 8,
      })),
    );
  }

  // Filter repeating running headers/footers and standalone page numbers.
  const normalizeHeader = (s) => s.replace(/\d+/g, '#').toLowerCase();
  const counts = {};
  for (const lines of pages) {
    const edges = new Set(
      [...lines.slice(0, 2), ...lines.slice(-2)].map((o) => o.s),
    );
    for (const s of edges) {
      const key = normalizeHeader(s);
      counts[key] = (counts[key] || 0) + 1;
    }
  }

  const repeatLimit = Math.max(3, pages.length * 0.3);
  const parts = pages.map((lines, idx) => {
    const total = lines.length;
    const keep = lines.filter(
      (line, j) =>
        !(
          (j < 2 || j >= total - 2) &&
          (counts[normalizeHeader(line.s)] >= repeatLimit ||
            /^(page\s*)?\d{1,4}$/i.test(line.s))
        ),
    );
    const text = keep
      .map((line) => (line.b ? '\n\n' : ' ') + line.s)
      .join('')
      .replace(/([a-z])- ([a-z])/g, '$1$2');

    return { label: `Page ${idx + 1}`, pg: idx + 1, text };
  });

  return { parts, pdf_pages: pdf.numPages };
}

async function readEpub(file, onStatus) {
  const zip = await window.JSZip.loadAsync(await file.arrayBuffer());
  const readZipText = async (path) => {
    const entry = zip.file(path) || zip.file(decodeURIComponent(path));
    return entry ? await entry.async('string') : '';
  };
  const parseXml = (src) => new DOMParser().parseFromString(src, 'text/xml');

  const containerXml = parseXml(await readZipText('META-INF/container.xml'));
  const rootPath = containerXml
    .querySelector('rootfile')
    .getAttribute('full-path');
  const opf = parseXml(await readZipText(rootPath));
  const baseDir = rootPath.includes('/')
    ? rootPath.slice(0, rootPath.lastIndexOf('/') + 1)
    : '';

  const manifest = {};
  opf.querySelectorAll('manifest > item').forEach((item) => {
    manifest[item.getAttribute('id')] = item.getAttribute('href');
  });

  const spineItems = [...opf.querySelectorAll('spine > itemref')];
  const parts = [];
  const blockSelector = 'p,div,h1,h2,h3,h4,h5,h6,li,blockquote,pre,dt,dd';

  for (let i = 0; i < spineItems.length; i++) {
    onStatus(`Section ${i + 1} / ${spineItems.length}`);
    const href = manifest[spineItems[i].getAttribute('idref')];
    if (!href) continue;

    const doc = new DOMParser().parseFromString(
      await readZipText(baseDir + href),
      'text/html',
    );
    doc.querySelectorAll('script,style').forEach((el) => el.remove());

    const heading = doc.querySelector('h1,h2,h3');
    const label =
      heading && heading.textContent.trim()
        ? heading.textContent.trim().replace(/\s+/g, ' ').slice(0, 60)
        : `Section ${i + 1}`;

    const blocks = [...doc.body.querySelectorAll(blockSelector)].filter(
      (el) => !el.querySelector(blockSelector),
    );
    const text = blocks.length
      ? blocks
          .map((el) => {
            const clean = el.textContent.replace(/\s+/g, ' ').trim();
            if (!clean) return '';
            const prefix = /^H[1-3]$/.test(el.tagName) ? '\u0001' : '';
            return prefix + clean;
          })
          .filter(Boolean)
          .join('\n\n')
      : doc.body
        ? doc.body.textContent
        : '';

    parts.push({ label, pg: null, text });
  }

  return { parts, pdf_pages: 0 };
}
