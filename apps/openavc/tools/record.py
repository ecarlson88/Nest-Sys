"""Records a panel's session with a real OpenAVC server, as test data.

    python3 record.py http://LAN_ADDRESS:8080 USER PASSWORD OUT_DIR

The server runs the project beside this file, with panels approved. Use the
computer's LAN address: a panel on 127.0.0.1 is let in without approval.
Needs `websockets`. Cookie values are never written, only their names.
"""

import asyncio
import base64
import json
import pathlib
import re
import sys
import urllib.request

import websockets

QUERY = "client=panel&peers=named&namespaces=device,var,ui,system,plugin,isc"

# One of each frame a panel sends, as the screen would.
SENT = [
    {"type": "ui.press", "element_id": "btn_on"},
    {"type": "ui.release", "element_id": "btn_on"},
    {"type": "ui.press", "element_id": "btn_lights"},
    {"type": "ui.release", "element_id": "btn_lights"},
    {"type": "ui.toggle_off", "element_id": "btn_lights"},
    {"type": "ui.release", "element_id": "btn_lights"},
    {"type": "ui.press", "element_id": "btn_screen"},
    {"type": "ui.release", "element_id": "btn_screen"},
    {"type": "ui.change", "element_id": "sld_level", "value": 40},
    {"type": "ui.change", "element_id": "fad_mic", "value": -12.5},
    {"type": "ui.change", "element_id": "sel_source", "value": "hdmi2"},
    {"type": "ui.select", "element_id": "lst_preset", "value": "2"},
    {"type": "ui.press", "element_id": "no_such_button"},
    {"type": "log.subscribe"},
]


def request(url, method="GET", headers=None):
    body = b"{}" if method == "POST" else None
    headers = {"Content-Type": "application/json", **(headers or {})}
    call = urllib.request.Request(url, data=body, method=method, headers=headers)
    with urllib.request.urlopen(call, timeout=10) as answer:
        return answer.status, answer.headers.get_all("Set-Cookie") or [], json.load(answer)


async def main(base, user, password, out):
    out = pathlib.Path(out)
    admin = {"Authorization": "Basic " + base64.b64encode(f"{user}:{password}".encode()).decode()}
    steps, jar = [], {}

    def check_in(step):
        headers = {"Cookie": f"{jar['name']}={jar['value']}"} if jar else {}
        status, cookies, body = request(f"{base}/api/panel/access", headers=headers)
        for cookie in cookies:
            jar["name"], jar["value"] = cookie.split(";")[0].split("=", 1)
        name = re.sub(r"[0-9a-f]{8,}$", "0" * 12, jar["name"]) if cookies else None
        steps.append({"step": step, "status": status, "set_cookie_name": name, "body": body})
        return body

    def decide(what):
        _, _, listed = request(f"{base}/api/panel/devices", headers=admin)
        found = [d for d in listed["pending"] + listed.get("approved", []) if d.get("id") == jar["value"].split(".")[0]]
        request(f"{base}/api/panel/devices/{found[0]['id']}/{what}", "POST", admin)

    check_in("new")
    check_in("pending")
    decide("approve")
    check_in("approved")

    frames = []
    url = f"{base.replace('http', 'ws', 1)}/ws?{QUERY}"
    async with websockets.connect(url, additional_headers={"Cookie": f"{jar['name']}={jar['value']}"}) as ws:

        async def drain(seconds):
            try:
                while True:
                    frames.append({"from": "server", "frame": json.loads(await asyncio.wait_for(ws.recv(), seconds))})
            except asyncio.TimeoutError:
                pass

        await drain(1.5)
        for frame in SENT:
            frames.append({"from": "panel", "frame": frame})
            await ws.send(json.dumps(frame))
            await drain(0.6)
        revoke = f"{base}/api/panel/devices/{jar['value'].split('.')[0]}"
        await asyncio.to_thread(request, revoke, "DELETE", admin)
        try:
            await drain(5)
            print("still open after a revoke")
        except websockets.ConnectionClosed as closed:
            print("revoked: close", closed.rcvd)

    jar.clear()
    check_in("new again")
    decide("deny")
    check_in("denied")

    (out / "check_in.json").write_text(json.dumps(steps, indent=2) + "\n")
    lines = [json.dumps(f, ensure_ascii=False) for f in frames]
    (out / "session.jsonl").write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    asyncio.run(main(*sys.argv[1:5]))
