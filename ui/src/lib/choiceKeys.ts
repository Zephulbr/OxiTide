/// Where a key moves the choice in a radio group of `count` options, `at` being the one that has
/// the focus: the arrows step and wrap, Home and End go to the ends. Null for any other key. The
/// choice control (`Segmented`) and the picture tiles (`PictureTiles`) share it.
export function choiceKey(key: string, at: number, count: number): number | null {
  switch (key) {
    case "ArrowLeft":
    case "ArrowUp":
      return (at - 1 + count) % count;
    case "ArrowRight":
    case "ArrowDown":
      return (at + 1) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}