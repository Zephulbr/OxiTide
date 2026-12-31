/// The room's picture, softened once. A blur that is worked out while the picture drifts is worked out for every frame,
/// and that takes a phone most of the time it has for one.

/// Pixels each way. There is nothing sharp in it, so a small one stretched over the screen looks the same.
const SIDE = 96;
/// The blur, as a part of the picture's side: 56 px on a phone.
const BLUR = 1 / 16;

/// Safari has no filter on a canvas. There the picture is blurred where it is shown.
export const softens =
  typeof CanvasRenderingContext2D !== "undefined" && "filter" in CanvasRenderingContext2D.prototype;

/// Draws `picture` on `canvas`, soft, `saturate` times as colourful and `light` times as bright. One that did not load
/// leaves it empty.
/// The picture may come from TIDAL's server: the canvas can then be shown but not read, and nothing reads it.
export function soften(canvas: HTMLCanvasElement, picture: HTMLImageElement, saturate: number, light: number) {
  canvas.width = SIDE;
  canvas.height = SIDE;
  const pen = canvas.getContext("2d");
  const { naturalWidth: width, naturalHeight: height } = picture;
  if (!pen || !width || !height) return;
  const scale = SIDE / Math.min(width, height);
  pen.filter = `blur(${SIDE * BLUR}px) saturate(${saturate}) brightness(${light})`;
  pen.drawImage(picture, (SIDE - width * scale) / 2, (SIDE - height * scale) / 2, width * scale, height * scale);
}
