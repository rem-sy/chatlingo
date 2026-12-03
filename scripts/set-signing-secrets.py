#!/usr/bin/env python3
"""把 Tauri 更新签名密钥写入 GitHub Actions Secrets（libsodium sealed box）。"""
import base64
import json
import re
import sys
import urllib.request
from pathlib import Path
from nacl import encoding, public

REPO = "rem-sy/chatlingo"
SIGNING = Path(r"D:\hobby\产物\chatlingo\signing")
KEY = (SIGNING / "chatlingo.key").read_text(encoding="utf-8").strip()
PASSWORD = (SIGNING / "chatlingo.key.password.txt").read_text(encoding="utf-8").strip()

cred = (Path.home() / ".git-credentials").read_text().strip()
m = re.search(r"github\.com:[^:]+:([^@\s]+)@", cred) or re.search(r":(gh[a-z]_[A-Za-z0-9_]+)@", cred)
token = m.group(1)

def api(path, data=None):
    req = urllib.request.Request(
        f"https://api.github.com{path}",
        data=json.dumps(data).encode() if data else None,
        headers={"Authorization": f"token {token}", "Accept": "application/vnd.github+json",
                 "Content-Type": "application/json"},
        method="PUT" if data else "GET",
    )
    with urllib.request.urlopen(req) as r:
        return json.loads(r.read())

pk = api(f"/repos/{REPO}/actions/secrets/public-key")
pk_obj = public.PublicKey(pk["key"].encode(), encoding.Base64Encoder())
sealed = public.SealedBox(pk_obj).encrypt(KEY.encode())
enc = base64.b64encode(sealed).decode()

enc = base64.b64encode(sealed).decode()
api(f"/repos/{REPO}/actions/secrets/TAURI_SIGNING_PRIVATE_KEY",
    {"encrypted_value": enc, "key_id": pk["key_id"]})
print("[secret] TAURI_SIGNING_PRIVATE_KEY OK")

pw_sealed = base64.b64encode(public.SealedBox(pk_obj).encrypt(PASSWORD.encode())).decode()
api(f"/repos/{REPO}/actions/secrets/TAURI_SIGNING_PRIVATE_KEY_PASSWORD",
    {"encrypted_value": pw_sealed, "key_id": pk["key_id"]})
print("[secret] TAURI_SIGNING_PRIVATE_KEY_PASSWORD OK")
