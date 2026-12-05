'use strict';

const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');

const args = process.argv.slice(1).filter(value => value !== '--');
const root = args[0];
const dshStartedAt = Number(args[1]);
const cache = new Map();
const MAGIC = 0xfd2fb528;

function frameEnd(data, start) {
  let offset = start;
  if (data.length - offset < 5 || data.readUInt32LE(offset) !== MAGIC) return null;
  offset += 4;
  const descriptor = data[offset++];
  if ((descriptor & 0x18) !== 0) return null;

  const contentSizeFlag = descriptor >>> 6;
  const singleSegment = (descriptor & 0x20) !== 0;
  const hasChecksum = (descriptor & 0x04) !== 0;
  const dictionaryFlag = descriptor & 0x03;
  const dictionaryBytes = dictionaryFlag === 3 ? 4 : dictionaryFlag;
  const contentSizeBytes = contentSizeFlag === 0
    ? (singleSegment ? 1 : 0)
    : 1 << contentSizeFlag;
  const remainingHeaderBytes = (singleSegment ? 0 : 1) + dictionaryBytes + contentSizeBytes;
  if (data.length - offset < remainingHeaderBytes) return null;
  offset += remainingHeaderBytes;

  for (;;) {
    if (data.length - offset < 3) return null;
    const header = data.readUIntLE(offset, 3);
    offset += 3;
    const lastBlock = (header & 1) !== 0;
    const blockType = (header >>> 1) & 0x03;
    const blockSize = header >>> 3;
    if (blockType === 0x03) return null;
    const payloadBytes = blockType === 0x01 ? 1 : blockSize;
    if (data.length - offset < payloadBytes) return null;
    offset += payloadBytes;
    if (lastBlock) break;
  }

  if (hasChecksum) {
    if (data.length - offset < 4) return null;
    offset += 4;
  }
  return offset;
}

function logVersion(file) {
  const match = path.basename(file).match(/^session(?:\.v([1-9]\d*))?\.jsonl(?:\.zstd)?$/);
  return match ? Number(match[1] || 0) : -1;
}

function latestLogs(directory, selected) {
  let entries;
  try {
    entries = fs.readdirSync(directory, { withFileTypes: true });
  } catch {
    return;
  }
  for (const entry of entries) {
    const file = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      latestLogs(file, selected);
      continue;
    }
    if (!entry.isFile()) continue;
    const version = logVersion(file);
    if (version < 0) continue;
    const previous = selected.get(directory);
    if (!previous || version > previous.version) selected.set(directory, { file, version });
  }
}

function decodeLog(file) {
  const stat = fs.statSync(file);
  const signature = `${stat.size}:${stat.mtimeMs}`;
  const remembered = cache.get(file);
  if (remembered && remembered.signature === signature) return remembered.active;

  const bytes = fs.readFileSync(file);
  let text = '';
  if (file.endsWith('.zstd')) {
    let offset = 0;
    while (offset < bytes.length) {
      const end = frameEnd(bytes, offset);
      if (end === null) break; // Ignore an append that is still being written.
      text += zlib.zstdDecompressSync(bytes.subarray(offset, end)).toString('utf8');
      offset = end;
    }
  } else {
    text = bytes.toString('utf8');
  }

  let inTurn = false;
  let turnStartedAt = 0;
  for (const line of text.split(/\r?\n/)) {
    if (!line) continue;
    let event;
    try {
      event = JSON.parse(line);
    } catch {
      continue;
    }
    if (event.type === 'turn/start') {
      inTurn = true;
      turnStartedAt = Number(event.time) || 0;
    } else if (event.type === 'turn/end') {
      inTurn = false;
      turnStartedAt = 0;
    }
  }

  const active = inTurn && turnStartedAt >= dshStartedAt - 5000;
  cache.set(file, { signature, active });
  return active;
}

function poll() {
  let active = false;
  const seen = new Set();
  try {
    const selected = new Map();
    latestLogs(root, selected);
    for (const { file } of selected.values()) {
      seen.add(file);
      try {
        if (decodeLog(file)) active = true;
      } catch {
        cache.delete(file);
      }
    }
  } catch {
    active = false;
  }
  for (const file of cache.keys()) {
    if (!seen.has(file)) cache.delete(file);
  }
  process.stdout.write(active ? '1\n' : '0\n');
}

if (root && Number.isFinite(dshStartedAt)) {
  poll();
  setInterval(poll, 1000);
} else {
  process.stdout.write('0\n');
}
