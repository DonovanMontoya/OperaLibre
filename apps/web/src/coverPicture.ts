import { mediaUrl } from "./api";
import { orderCoverSources } from "./bookCover";
import { fetchWithTimeout } from "./fetchWithTimeout";
import { getOfflineCoverUrl, releaseOfflineMediaUrl } from "./offline";
import type { Book } from "./types";

export type CoverPicture = {
  bookId: string | null;
  title: string;
  /** A square copy of the cover, kept so the puzzle works offline too. */
  image: string;
};

const IMAGE_SIZE = 960;
// iPad boards can approach 600 points on a 2× display.
const IOS_IMAGE_SIZE = 1200;

export function bookHasCover(book: Book): boolean {
  return !!book.coverArtUrl || !!book.localCoverPath;
}

async function coverSources(book: Book, preferOriginal: boolean): Promise<string[]> {
  const local = await getOfflineCoverUrl(book, true).catch(() => null);
  const original = book.coverArtUrl ? mediaUrl(book.coverArtUrl) : null;
  return orderCoverSources(local, original, preferOriginal, navigator.onLine !== false);
}

export function loadImage(source: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const image = new Image();
    image.onload = () => resolve(image);
    image.onerror = () => reject(new Error("Cover did not load"));
    image.src = source;
  });
}

/**
 * Reads the cover's pixels. It is fetched into a blob first: a canvas drawn
 * from a cross-origin image (a remote server, a native file URL) refuses to
 * give its pixels back, while a blob URL is always this page's own.
 */
async function coverImage(source: string, signal: AbortSignal): Promise<HTMLImageElement> {
  const blob = await fetchWithTimeout(source, { signal }, async (response) => {
    if (!response.ok) throw new Error(`Cover request failed (${response.status})`);
    return response.blob();
  }, 5000);
  const url = URL.createObjectURL(blob);
  try {
    return await loadImage(url);
  } finally {
    URL.revokeObjectURL(url);
  }
}

/** The book's cover, ready to draw into a picture; null when it has none that can be read. */
export async function loadCoverImage(book: Book, signal: AbortSignal): Promise<HTMLImageElement | null> {
  if (!bookHasCover(book)) return null;
  const made = await makeCoverPicture(book, signal);
  return made && loadImage(made.picture.image);
}

function drawSquare(image: HTMLImageElement, size: number): CanvasRenderingContext2D | null {
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const context = canvas.getContext("2d");
  if (!context) return null;
  // Audiobook art is square, but a print cover is not: take the centre.
  const side = Math.min(image.naturalWidth, image.naturalHeight);
  context.imageSmoothingQuality = "high";
  context.drawImage(image, (image.naturalWidth - side) / 2, (image.naturalHeight - side) / 2, side, side, 0, 0, size, size);
  return context;
}

function hasTileDetail(square: CanvasRenderingContext2D, size: number): boolean {
  const sample = document.createElement("canvas");
  const stride = size * 8;
  sample.width = sample.height = stride;
  const context = sample.getContext("2d");
  if (!context) return true;
  context.drawImage(square.canvas, 0, 0, stride, stride);
  const { data } = context.getImageData(0, 0, stride, stride);
  // A broad, flat patch reads as another gap. Sample the pieces at the
  // requested cut and prefer art with color or light variation throughout.
  for (let row = 0; row < stride; row += 8) {
    for (let col = 0; col < stride; col += 8) {
      const low = [255, 255, 255];
      const high = [0, 0, 0];
      for (let y = row; y < row + 8; y++) {
        for (let x = col; x < col + 8; x++) {
          const pixel = (y * stride + x) * 4;
          for (let channel = 0; channel < 3; channel++) {
            low[channel] = Math.min(low[channel], data[pixel + channel]);
            high[channel] = Math.max(high[channel], data[pixel + channel]);
          }
        }
      }
      if (high.every((value, channel) => value - low[channel] < 32)) return false;
    }
  }
  return true;
}

export async function makeCoverPicture(
  book: Book, signal: AbortSignal, detailSize?: number
): Promise<{ picture: CoverPicture; detailed: boolean } | null> {
  const sources = await coverSources(book, detailSize !== undefined && navigator.onLine);
  const imageSize = detailSize === undefined ? IMAGE_SIZE : IOS_IMAGE_SIZE;
  try {
    for (const source of sources) {
      try {
        const image = await coverImage(source, signal);
        const square = drawSquare(image, Math.min(image.naturalWidth, image.naturalHeight, imageSize));
        if (!square) return null;
        return {
          picture: { bookId: book.id, title: book.title, image: square.canvas.toDataURL("image/jpeg", detailSize ? 0.92 : 0.88) },
          detailed: detailSize === undefined || hasTileDetail(square, detailSize)
        };
      } catch (error) {
        if (signal.aborted) throw error;
      }
    }
    return null;
  } finally {
    sources.forEach(releaseOfflineMediaUrl);
  }
}

/**
 * A plate of our own for a library with no readable covers: a bound board
 * with a ruled frame and lettering, so every tile has something to place.
 */
export function fallbackPicture(): CoverPicture {
  const side = 480;
  const canvas = document.createElement("canvas");
  canvas.width = side;
  canvas.height = side;
  const context = canvas.getContext("2d")!;
  const cloth = context.createLinearGradient(0, 0, side, side);
  cloth.addColorStop(0, "#7d2f2a");
  cloth.addColorStop(1, "#3d1512");
  context.fillStyle = cloth;
  context.fillRect(0, 0, side, side);
  context.strokeStyle = "#d9b574";
  context.lineWidth = 6;
  context.strokeRect(28, 28, side - 56, side - 56);
  context.lineWidth = 2;
  context.strokeRect(44, 44, side - 88, side - 88);
  for (const [x, y] of [[44, 44], [side - 44, 44], [44, side - 44], [side - 44, side - 44]]) {
    context.beginPath();
    context.arc(x, y, 14, 0, Math.PI * 2);
    context.fillStyle = "#d9b574";
    context.fill();
  }
  context.fillStyle = "#f0dcae";
  context.textAlign = "center";
  context.textBaseline = "middle";
  context.font = "600 150px Fraunces, Georgia, serif";
  context.fillText("O", side / 2, side * 0.38);
  context.font = "600 56px Fraunces, Georgia, serif";
  context.fillText("OperaLibre", side / 2, side * 0.66);
  context.font = "italic 28px Fraunces, Georgia, serif";
  context.fillText("the parlour edition", side / 2, side * 0.78);
  return { bookId: null, title: "The parlour plate", image: canvas.toDataURL("image/jpeg", 0.82) };
}
