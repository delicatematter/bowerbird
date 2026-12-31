# Receive a webhook

An automation can send a webhook: one `POST` with JSON to an address of yours. Each is signed, so your receiver can tell that it came from your Bowerbird.

Set it up in Settings > Automations: add the action **Send webhook**, fill in the URL, and add headers if the receiver asks for any. In a script the action is `webhook_send()`.

## The request

```http
POST /hook HTTP/1.1
Content-Type: application/json
X-BB-Sig: eyJhbGciOiJFUzM4NCIsImtpZCI6...

{
  "id": "webhook_0VdydslcM5axCbP2D",
  "at": "2026-12-27T12:00:00Z",
  "trigger": "title.matched",
  "automation": "Tell the house",
  "title": { "name": "Salt Meridian", "kind": "film", "year": 2016, "tags": ["film"], ... },
  "season": null,
  "release": { "name": "Salt.Meridian.2016.1080p.BluRay.x264-DEMO", "size_gb": 9.4, "tracker": "example", "episodes": 1 }
}
```

| Field | What it is |
|---|---|
| `id` | The webhook's own id |
| `at` | When the step was reached, UTC |
| `trigger` | The step: `title.requested`, `title.identified`, `title.metadata_refreshed`, `title.matched`, `title.download_started`, `title.download_stalled`, `title.placed`, `title.enumerated` or `season.enumerated` |
| `automation` | The automation's name |
| `title` | The film or show, as a script reads it. What is not known at the trigger is `null` or empty. |
| `season` | The season, at `season.enumerated`: its number, whether it is ongoing, and what is held and played of it, with the episodes in the library and in total. `null` at the others. |
| `release` | The release, at `title.matched`, `title.placed` and the two of a download. `null` at the others. |

The body has these fields at every trigger. **Test** on the automation's page shows the whole body and sends nothing.

## Check the signature

`X-BB-Sig` is a JWS in compact form ([RFC 7515](https://www.rfc-editor.org/rfc/rfc7515)), signed with ES384: ECDSA on P-384 with SHA-384. Its payload is the request's body, so it is left out between the two dots.

Download the public key on the automation's page or in Settings > Advanced: as PEM for OpenSSL and most languages, as a JWK for JavaScript and web libraries. Then, for each request:

1. Put the body, as base64url with no padding, between the two dots. Take the bytes as they came, before any JSON is parsed.
2. Verify that JWS with the public key. Accept `ES384` alone.
3. Read its protected header, and refuse the request unless:
   - `iat`, the time it was sent in Unix seconds, is at most 5 minutes from now.
   - `url` is your receiver's URL as you typed it in Bowerbird. This stops a request that was sent to another receiver.
4. To act on each webhook once, answer 2xx to a body `id` you have seen before and do nothing else. It comes again when your answer was lost.

In Python, with `pyjwt[crypto]`:

```python
import base64, json, time
import jwt

PUBLIC_KEY = open("bowerbird-webhook.pem").read()
URL = "https://receiver.example/hook"

def read_webhook(signature: str, body: bytes) -> dict:
    """The webhook's JSON. Raises when the request is not from your Bowerbird."""
    header, _, mac = signature.split(".")
    payload = base64.urlsafe_b64encode(body).rstrip(b"=").decode()
    jws = jwt.PyJWS().decode_complete(f"{header}.{payload}.{mac}", PUBLIC_KEY, algorithms=["ES384"])
    if abs(time.time() - jws["header"]["iat"]) > 300:
        raise ValueError("too old")
    if jws["header"]["url"] != URL:
        raise ValueError("sent to another receiver")
    return json.loads(jws["payload"])

# In your receiver: read_webhook(request.headers["X-BB-Sig"], request.body)
```

## A new key

Rotate in Settings > Advanced makes a new key. Bowerbird signs with it from then on, and the old one is gone. Give each receiver the new public key. The protected header's `kid` names the key: the RFC 7638 thumbprint of its JWK, which is the `kid` in the JWK you download.

Older builds signed with ES256, on P-256. At its first start after the update, Bowerbird replaces such a key with one on P-384, as Rotate would. Give each receiver the new public key, and have it accept `ES384`.

## What to answer

Answer with a 2xx status within 10 seconds. Anything else counts as failed, a redirect too. The automation then shows Failed, and a warning says why. Bowerbird sends the same webhook again after 5 minutes, then after 10, and so on up to an hour apart, until your receiver takes it or the next try would come an hour or more after the first. Then it is given up and never sent again. With that hour it is tried five times, the last about 50 minutes after the first. To give a receiver longer, raise `webhook.max_retry_duration` in Settings > Advanced.

When your receiver takes one, the others of that automation that wait are sent at once, oldest first. The warning closes when a later webhook is taken.

The body stays the same at each try, with its `id` and `at`. The signature is new, so its `iat` is the time of that try. Webhooks can arrive out of order.

A webhook changes nothing in Bowerbird. The step it tells of goes on whatever the receiver answers.

## Addresses and headers

- The URL is `http` or `https`, on your own network or on the internet. An `https` receiver needs a certificate from a public authority. A link-local address (`169.254.*` or `fe80:`) is refused, as cloud machines give out their passwords there.
- The URL holds no user name or password, and no `#` part. It can have a query, such as `?wait=true`. The URL is stored and exported as plain text, so a receiver's key goes in a header.
- A header's value is stored encrypted and not shown again. Export leaves it out.
- A script can add headers that are no secret: `webhook_send(#{"x-title": event.title.name})`. A header filled in on the page wins over one of the same name.
- Bowerbird sets `Content-Type`, `Host` and `X-BB-Sig` itself.
