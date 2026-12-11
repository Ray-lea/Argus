// Minimal 8-bit RGB/RGBA PNG encoder using node:zlib deflateSync and IEEE 802.3 CRC32.
import assert from "node:assert/strict";
import { deflateSync } from "node:zlib";

const SIGNATURE = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[i] = c >>> 0;
  }
  return table;
})();

/** IEEE 802.3 CRC32 over one or more buffers. */
export function crc32(...buffers) {
  let crc = 0xffffffff;
  for (const buffer of buffers) {
    for (let i = 0; i < buffer.length; i++) {
      crc = CRC_TABLE[(crc ^ buffer[i]) & 0xff] ^ (crc >>> 8);
    }
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const typeBytes = Buffer.from(type, "ascii");
  const head = Buffer.alloc(4);
  head.writeUInt32BE(data.length, 0);
  const tail = Buffer.alloc(4);
  tail.writeUInt32BE(crc32(typeBytes, data), 0);
  return Buffer.concat([head, typeBytes, data, tail]);
}

/**
 * Encodes an 8-bit RGB (`channels = 3`) or RGBA (`channels = 4`) image
 * `{ width, height, channels, data }` into a PNG buffer.
 */
export function encodePng({ width, height, channels = 4, data }) {
  assert(Number.isInteger(width) && width > 0, "PNG width must be a positive integer");
  assert(Number.isInteger(height) && height > 0, "PNG height must be a positive integer");
  assert(channels === 3 || channels === 4, "PNG channels must be 3 (RGB) or 4 (RGBA)");
  const stride = width * channels;
  assert(data && data.length === stride * height, "PNG data length must match width * height * channels");

  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // 8 bits per channel
  ihdr[9] = channels === 3 ? 2 : 6; // truecolor RGB or RGBA
  ihdr[10] = 0; // deflate compression
  ihdr[11] = 0; // adaptive filtering
  ihdr[12] = 0; // non-interlaced

  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y++) {
    const rowStart = y * (stride + 1);
    raw[rowStart] = 0; // filter type 0 (None)
    Buffer.from(data.buffer, data.byteOffset + y * stride, stride).copy(raw, rowStart + 1);
  }

  return Buffer.concat([SIGNATURE, chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}
