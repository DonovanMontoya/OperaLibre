import { SettingsToggle } from "./SettingsToggle";
import { useState } from "react";
import { deviceGiftReceiving } from "./giftReceiving";

export function GiftReceivingSetting() {
  const [enabled, setEnabled] = useState(() => deviceGiftReceiving.enabled());
  return (
    <SettingsToggle
      label="Receive book gifts"
      enabled={enabled}
      onToggle={() => { deviceGiftReceiving.set(!enabled); setEnabled(!enabled); }}
    >
      Experimental. Opens gift links from people who run their own OperaLibre server. Nothing downloads until you accept a gift. Remembered on this device.
    </SettingsToggle>
  );
}
