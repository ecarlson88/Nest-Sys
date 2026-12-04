// The sign-in relay's checks (index.html uses them). Spotify sends the phone
// here, over HTTPS, with the sign-in's answer; the unit's own address travels
// in `state`, which the app made: base64url, without padding, of
// "<nonce>.<a.b.c.d>:<port>", the nonce 32 lowercase hex digits. Only a
// private IPv4 address is forwarded to, so this page cannot be used to send
// anyone anywhere else. The table of cases (cases.json) is shared with the app.

const STATE_MAX = 128;
const CODE = /^[A-Za-z0-9._~-]{1,2048}$/;
const ERROR = /^[a-z_]{1,64}$/;
const TEXT = /^[0-9a-f]{32}\.((?:0|[1-9][0-9]{0,2})(?:\.(?:0|[1-9][0-9]{0,2})){3}):([1-9][0-9]{0,4})$/;

function b64urlDecode(s) {
  if (!/^[A-Za-z0-9_-]+$/.test(s)) return null;
  try {
    const text = atob(s.replace(/-/g, "+").replace(/_/g, "/"));
    // Only the one spelling the app writes: no stray bits at the end.
    const again = btoa(text).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
    return again === s ? text : null;
  } catch {
    return null;
  }
}

function isPrivate([a, b]) {
  return a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168);
}

/** The unit's "ip:port" from a sign-in state, or null if it is not one. */
export function unitAddress(state) {
  if (typeof state !== "string" || state.length === 0 || state.length > STATE_MAX) return null;
  const text = b64urlDecode(state);
  const m = text === null ? null : TEXT.exec(text);
  if (!m) return null;
  const parts = m[1].split(".").map(Number);
  const port = Number(m[2]);
  if (parts.some((p) => p > 255) || port > 65535 || !isPrivate(parts)) return null;
  return `${m[1]}:${port}`;
}

/** Where to send the phone for this page's query string, or null. */
export function forward(query) {
  const q = new URLSearchParams(query);
  const one = (name) => (q.getAll(name).length === 1 ? q.get(name) : null);
  const state = one("state");
  const address = unitAddress(state);
  if (address === null) return null;
  const code = q.has("code") ? one("code") : undefined;
  const error = q.has("error") ? one("error") : undefined;
  if ((code === undefined) === (error === undefined)) return null;
  // Every value passed on is made only of characters a URL needs no escape for.
  if (code !== undefined) {
    if (code === null || !CODE.test(code)) return null;
    return `http://${address}/callback?code=${code}&state=${state}`;
  }
  if (error === null || !ERROR.test(error)) return null;
  return `http://${address}/callback?error=${error}&state=${state}`;
}
