import { SettingsToggle } from "./SettingsToggle";
import { useSyncExternalStore } from "react";
import { deviceGiftReceiving, subscribeGiftReceiving } from "./giftReceiving";
import { OpenGiftButton } from "./OpenGiftButton";

export function GiftReceivingSetting() {
  const enabled = useSyncExternalStore(subscribeGiftReceiving, deviceGiftReceiving.enabled, () => false);
  return (
    <SettingsToggle
      label="Receive book gifts"
      enabled={enabled}
      onToggle={() => deviceGiftReceiving.set(!enabled)}
    >
      Experimental. Nothing downloads until you accept a book.
      <OpenGiftButton className="gift-open-link" />
    </SettingsToggle>
  );
}
