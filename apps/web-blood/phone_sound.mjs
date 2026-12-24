// Sound files as a listener would have them on a phone: with the atoms and frames that name them, and real sound after.
import { wav } from "./player_books.mjs"; import { png } from "./shelf_books.mjs";
const latin = s => Buffer.from(s, "latin1"), u32 = n => { const b = Buffer.alloc(4); b.writeUInt32BE(n); return b; }, u16 = n => { const b = Buffer.alloc(2); b.writeUInt16BE(n); return b; }, box = (type, ...of) => { const b = Buffer.concat(of); return Buffer.concat([u32(b.length + 8), latin(type), b]); };
const data = (kind, bytes) => box("data", u32(kind), u32(0), bytes), said = (type, s) => box(type, data(1, Buffer.from(s))), free = (name, s) => box("----", box("mean", u32(0), latin("com.apple.iTunes")), box("name", u32(0), latin(name)), data(1, Buffer.from(s)));
const mvhd = seconds => box("mvhd", u32(0), u32(0), u32(0), u32(1000), u32(seconds * 1000), Buffer.alloc(80)), chpl = marks => box("chpl", u32(0x01000000), u32(0), Buffer.from([marks.length]), ...marks.map(([s, name]) => { const b = Buffer.alloc(8); b.writeBigUInt64BE(BigInt(s * 1e7)); const n = Buffer.from(name); return Buffer.concat([b, Buffer.from([n.length]), n]); }));
export const PICTURE = png(24, 24, [40, 90, 140]);
// An .m4b that says who and what it is. There is no sound in it.
export function m4b({ seconds = 3600, title, author, album, narrator, words, genre, day, asin, marks = [], picture = PICTURE, late = false } = {}) {
  const items = [title && said("\xa9nam", title), author && said("\xa9ART", author), album && said("\xa9alb", album), genre && said("\xa9gen", genre), day && said("\xa9day", day), words && said("desc", words), narrator && free("NARRATOR", narrator), asin && free("ASIN", asin), picture && box("covr", data(14, picture))].filter(Boolean);
  const moov = box("moov", mvhd(seconds), box("udta", ...(marks.length ? [chpl(marks)] : []), box("meta", u32(0), box("hdlr", u32(0), u32(0), latin("mdir"), latin("appl"), u32(0), u32(0), Buffer.from([0])), box("ilst", ...items)))), kind = box("ftyp", latin("M4B "), u32(0), latin("M4B mp42isom")), sound = box("mdat", Buffer.alloc(300000, 7));
  return Buffer.concat(late ? [kind, sound, moov] : [kind, moov, sound]);
}
// ID3 in front of sound that a browser plays by its content, whatever the file is called.
export function mp3({ title, artist, album, track, picture, seconds = 60 } = {}) {
  const frame = (id, b) => Buffer.concat([latin(id), u32(b.length), u16(0), b]), text = (id, s) => frame(id, Buffer.concat([Buffer.from([3]), Buffer.from(s)]));
  const all = Buffer.concat([title && text("TIT2", title), artist && text("TPE1", artist), album && text("TALB", album), track && text("TRCK", track), picture && frame("APIC", Buffer.concat([Buffer.from([0]), latin("image/png\0"), Buffer.from([3, 0]), picture])), text("TLEN", `${seconds * 1000}`), Buffer.alloc(40)].filter(Boolean)), n = all.length;
  return Buffer.concat([latin("ID3"), Buffer.from([3, 0, 0, n >> 21 & 127, n >> 14 & 127, n >> 7 & 127, n & 127]), all, Buffer.alloc(2000, 0)]);
}
export { wav };
