export function jellyfinMediaPath(path: string, token: string | null) {
  if (!token) {
    return path;
  }
  const separator = path.includes("?") ? "&" : "?";
  return `${path}${separator}ApiKey=${encodeURIComponent(token)}`;
}
