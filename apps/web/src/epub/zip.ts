/** Minimal bounded ZIP archive reader for whole-file EPUB ArrayBuffers.
 * Supports Stored (0) and Deflate (8) via the platform's DecompressionStream. */

const EOCD_SIGNATURE = 0x06054b50;
const ZIP64_EOCD_LOCATOR_SIGNATURE = 0x07064b50;
const ZIP64_EOCD_SIGNATURE = 0x06064b50;
const CENTRAL_HEADER_SIGNATURE = 0x02014b50;
const LOCAL_HEADER_SIGNATURE = 0x04034b50;

const MAX_ENTRY_BYTES = 64 * 1024 * 1024;
const MAX_ENTRIES = 50_000;

export interface ZipEntryMeta {
  name: string;
  compressionMethod: number;
  compressedSize: number;
  uncompressedSize: number;
  localHeaderOffset: number;
}

const utf8Decoder = new TextDecoder("utf-8", { fatal: false });

function normalizeEntryKey(path: string): string {
  const cleaned = path.replace(/^\/+/, "");
  try {
    return decodeURIComponent(cleaned);
  } catch {
    return cleaned;
  }
}

function readUint64Safe(view: DataView, offset: number): number {
  const lo = view.getUint32(offset, true);
  const hi = view.getUint32(offset + 4, true);
  return hi * 0x100000000 + lo;
}

async function inflateRawBounded(compressed: Uint8Array, limit: number): Promise<Uint8Array> {
  const stream = new DecompressionStream("deflate-raw");
  const writer = stream.writable.getWriter();
  // Create a clean ArrayBuffer-backed view for Web Streams compatibility.
  const copy = new Uint8Array(compressed.byteLength);
  copy.set(compressed);
  const writePromise = writer.write(copy).then(() => writer.close());
  // Prevent unhandled rejection if reader aborts early.
  writePromise.catch(() => undefined);

  const reader = stream.readable.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  try {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      total += value.byteLength;
      if (total > limit) {
        await reader.cancel();
        throw new Error("EPUB ZIP entry exceeds decompression size limit");
      }
      chunks.push(value);
    }
  } finally {
    reader.releaseLock();
  }
  await writePromise;

  const out = new Uint8Array(total);
  let pos = 0;
  for (const chunk of chunks) {
    out.set(chunk, pos);
    pos += chunk.byteLength;
  }
  return out;
}

export class ZipReader {
  private readonly bytes: Uint8Array;
  private readonly view: DataView;
  private readonly entries = new Map<string, ZipEntryMeta>();
  private readonly blobUrls = new Map<string, string>();

  private constructor(bytes: Uint8Array) {
    this.bytes = bytes;
    this.view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    this.parseCentralDirectory();
  }

  static open(buffer: ArrayBuffer | Uint8Array): ZipReader {
    const bytes = buffer instanceof Uint8Array
      ? buffer
      : new Uint8Array(buffer);
    return new ZipReader(bytes);
  }

  private parseCentralDirectory(): void {
    const len = this.bytes.byteLength;
    if (len < 22) {
      throw new Error("EPUB ZIP archive is truncated");
    }
    const minOffset = Math.max(0, len - 65557);
    let eocdOffset = -1;
    for (let i = len - 22; i >= minOffset; i -= 1) {
      if (this.view.getUint32(i, true) === EOCD_SIGNATURE) {
        const commentLen = this.view.getUint16(i + 20, true);
        if (i + 22 + commentLen === len) {
          eocdOffset = i;
          break;
        }
      }
    }
    if (eocdOffset < 0) {
      throw new Error("EPUB ZIP archive is missing central directory");
    }

    let entryCount = this.view.getUint16(eocdOffset + 10, true);
    let cdSize = this.view.getUint32(eocdOffset + 12, true);
    let cdOffset = this.view.getUint32(eocdOffset + 16, true);

    // Handle ZIP64 End of Central Directory if fields are saturated.
    if (entryCount === 0xffff || cdSize === 0xffffffff || cdOffset === 0xffffffff) {
      const locOffset = eocdOffset - 20;
      if (locOffset >= 0 && this.view.getUint32(locOffset, true) === ZIP64_EOCD_LOCATOR_SIGNATURE) {
        const z64Offset = readUint64Safe(this.view, locOffset + 8);
        if (z64Offset + 56 <= len && this.view.getUint32(z64Offset, true) === ZIP64_EOCD_SIGNATURE) {
          entryCount = readUint64Safe(this.view, z64Offset + 32);
          cdSize = readUint64Safe(this.view, z64Offset + 40);
          cdOffset = readUint64Safe(this.view, z64Offset + 48);
        }
      }
    }

    if (entryCount > MAX_ENTRIES || cdOffset + cdSize > len) {
      throw new Error("EPUB central directory is out of bounds");
    }

    let pos = cdOffset;
    const cdEnd = cdOffset + cdSize;
    for (let i = 0; i < entryCount && pos + 46 <= cdEnd; i += 1) {
      if (this.view.getUint32(pos, true) !== CENTRAL_HEADER_SIGNATURE) {
        throw new Error("Invalid ZIP central directory entry");
      }
      const compressionMethod = this.view.getUint16(pos + 10, true);
      let compressedSize = this.view.getUint32(pos + 20, true);
      let uncompressedSize = this.view.getUint32(pos + 24, true);
      const nameLen = this.view.getUint16(pos + 28, true);
      const extraLen = this.view.getUint16(pos + 30, true);
      const commentLen = this.view.getUint16(pos + 32, true);
      let localHeaderOffset = this.view.getUint32(pos + 42, true);

      const nameStart = pos + 46;
      const extraStart = nameStart + nameLen;
      const nextPos = extraStart + extraLen + commentLen;
      if (nextPos > cdEnd) {
        throw new Error("Truncated ZIP central directory entry");
      }

      if (uncompressedSize === 0xffffffff || compressedSize === 0xffffffff || localHeaderOffset === 0xffffffff) {
        let ex = extraStart;
        const exEnd = extraStart + extraLen;
        while (ex + 4 <= exEnd) {
          const headerId = this.view.getUint16(ex, true);
          const dataSize = this.view.getUint16(ex + 2, true);
          ex += 4;
          if (ex + dataSize > exEnd) break;
          if (headerId === 0x0001) {
            let cursor = ex;
            if (uncompressedSize === 0xffffffff && cursor + 8 <= ex + dataSize) {
              uncompressedSize = readUint64Safe(this.view, cursor);
              cursor += 8;
            }
            if (compressedSize === 0xffffffff && cursor + 8 <= ex + dataSize) {
              compressedSize = readUint64Safe(this.view, cursor);
              cursor += 8;
            }
            if (localHeaderOffset === 0xffffffff && cursor + 8 <= ex + dataSize) {
              localHeaderOffset = readUint64Safe(this.view, cursor);
            }
            break;
          }
          ex += dataSize;
        }
      }

      const name = utf8Decoder.decode(this.bytes.subarray(nameStart, extraStart));
      if (!name.endsWith("/") && !name.includes("\\") && !name.split("/").includes("..")) {
        this.entries.set(name, {
          name,
          compressionMethod,
          compressedSize,
          uncompressedSize,
          localHeaderOffset
        });
      }
      pos = nextPos;
    }
  }

  private lookup(path: string): ZipEntryMeta | undefined {
    const raw = path.replace(/^\/+/, "");
    return this.entries.get(raw) ?? this.entries.get(normalizeEntryKey(raw));
  }

  has(path: string): boolean {
    return this.lookup(path) !== undefined;
  }

  async getBytes(path: string): Promise<Uint8Array> {
    const entry = this.lookup(path);
    if (!entry) {
      throw new Error(`File not found in the epub: ${path}`);
    }
    if (entry.uncompressedSize > MAX_ENTRY_BYTES) {
      throw new Error(`EPUB entry exceeds size limit: ${path}`);
    }
    const off = entry.localHeaderOffset;
    if (off + 30 > this.bytes.byteLength || this.view.getUint32(off, true) !== LOCAL_HEADER_SIGNATURE) {
      throw new Error(`Invalid ZIP local header for ${path}`);
    }
    const localNameLen = this.view.getUint16(off + 26, true);
    const localExtraLen = this.view.getUint16(off + 28, true);
    const dataStart = off + 30 + localNameLen + localExtraLen;
    const dataEnd = dataStart + entry.compressedSize;
    if (dataEnd > this.bytes.byteLength) {
      throw new Error(`Truncated ZIP entry data for ${path}`);
    }
    const slice = this.bytes.subarray(dataStart, dataEnd);
    if (entry.compressionMethod === 0) {
      return slice.slice();
    }
    if (entry.compressionMethod === 8) {
      return inflateRawBounded(slice, MAX_ENTRY_BYTES);
    }
    throw new Error(`Unsupported ZIP compression method ${entry.compressionMethod} for ${path}`);
  }

  async getText(path: string): Promise<string> {
    const bytes = await this.getBytes(path);
    return utf8Decoder.decode(bytes);
  }

  async createUrl(path: string, mimeType = "application/octet-stream"): Promise<string> {
    const key = normalizeEntryKey(path);
    const existing = this.blobUrls.get(key);
    if (existing) return existing;
    const bytes = await this.getBytes(path);
    const copy = new Uint8Array(bytes.byteLength);
    copy.set(bytes);
    const url = URL.createObjectURL(new Blob([copy], { type: mimeType }));
    this.blobUrls.set(key, url);
    return url;
  }

  revokeUrl(url: string): void {
    for (const [key, stored] of this.blobUrls.entries()) {
      if (stored === url) {
        this.blobUrls.delete(key);
        URL.revokeObjectURL(url);
        return;
      }
    }
  }

  destroy(): void {
    for (const url of this.blobUrls.values()) {
      URL.revokeObjectURL(url);
    }
    this.blobUrls.clear();
  }
}
