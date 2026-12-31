// An output's icon, on the PC and on the phone (which cannot import `outputDevices.ts`: it has the PC's texts).
import type { DeviceKind } from "./api";
import type { IconName } from "./components/Icon.svelte";

/** The icons a device can be given; `DevicePrefs::icon` keeps their names. */
const CHOSEN: readonly IconName[] = [
  "speaker",
  "headphones",
  "radio-receiver",
  "monitor",
  "tv",
  "laptop",
  "usb",
  "bluetooth",
  "audio-lines",
];

/** The icon a device type gets when no icon was chosen. */
export function kindIcon(kind: DeviceKind): IconName {
  switch (kind) {
    case "headphones":
    case "headset":
      return "headphones";
    case "hdmi":
      return "monitor";
    case "spdif":
    case "line":
      return "cable";
    case "bluetooth":
      return "bluetooth";
    case "usb":
      return "usb";
    case "virtual":
      return "audio-lines";
    default:
      return "speaker";
  }
}

/** The icon `chosen` names, or null when it names none ("" is "from the device type"). */
export function chosenIcon(chosen: string): IconName | null {
  return CHOSEN.find((icon) => icon === chosen) ?? null;
}
