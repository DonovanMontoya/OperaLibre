import { Capacitor, registerPlugin } from "@capacitor/core";

const dictionary = registerPlugin<{ lookUp(options: { term: string }): Promise<void> }>("Dictionary");

/** Whether the device can show its own dictionary. Browsers offer pages no way to. */
export function hasDeviceDictionary(): boolean {
  return Capacitor.isPluginAvailable("Dictionary");
}

export function lookUpOnDevice(term: string): Promise<void> {
  return dictionary.lookUp({ term });
}
