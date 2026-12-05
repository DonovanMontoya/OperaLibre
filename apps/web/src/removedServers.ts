type KeyValueStore = Pick<Storage, "getItem" | "removeItem">;

const SERVER_TYPE_STORAGE_KEY = "operalibre.serverType";
const JELLYFIN_DEVICE_ID_STORAGE_KEY = "operalibre.jellyfinDeviceId";

export function dropRemovedServerConnection(storage: KeyValueStore, connectionKeys: readonly string[], supportsJellyfin = false): boolean {
  const serverType = storage.getItem(SERVER_TYPE_STORAGE_KEY);
  if (supportsJellyfin && serverType === "jellyfin") return false;
  storage.removeItem(SERVER_TYPE_STORAGE_KEY);
  storage.removeItem(JELLYFIN_DEVICE_ID_STORAGE_KEY);
  if (serverType === null || serverType === "operalibre") return false;
  for (const key of connectionKeys) storage.removeItem(key);
  return true;
}
