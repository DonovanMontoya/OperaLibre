/**
 * One path component of a file the app stores on the device, built from an id
 * or name the server supplied. Characters outside a portable set become `_`,
 * and a value that is empty or only dots (`.`, `..`) becomes as many `_`, so a
 * hostile id can never point at the folder above. Other ids keep the name their
 * existing downloads were stored under.
 */
export function safePathSegment(value: string) {
  const segment = value.replace(/[^A-Za-z0-9._-]/g, "_");
  return /^\.*$/.test(segment) ? "_".repeat(Math.max(1, segment.length)) : segment;
}
