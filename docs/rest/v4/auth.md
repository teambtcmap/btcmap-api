# Auth REST API (v4)

This document describes the authentication endpoints in REST API v4.

BTC Map issues opaque Bearer tokens. A token can be obtained in two ways:

- **Username + password** — see [Create Token](users.md#create-token).
- **Nostr (NIP-98)** — sign in with a Nostr keypair, described below.

Both paths mint the same kind of opaque Bearer token, sent as
`Authorization: Bearer <token>` on subsequent requests.

> [!NOTE]
> Unlike sign-in, [Sign Out](#sign-out) is **not** Nostr-specific: it revokes
> the Bearer token presented, whichever route minted it. Password login is
> still **not** under `/v4/auth`; it lives at
> `POST /v4/users/{username}/tokens` ([Create Token](users.md#create-token)),
> which takes the password in the JSON request body. Legacy clients may still
> send it in an `Authorization: Bearer <password>` header.

## Available Endpoints

- [Sign In with Nostr](#sign-in-with-nostr)
- [Sign Out](#sign-out)

## Server Configuration (NIP-98)

> [!IMPORTANT]
> Every NIP-98 endpoint (this one and [Link Nostr Identity](users.md#link-nostr-identity))
> verifies the signed event's `u` tag against the API's **configured public
> base URL**, taken from the `BTCMAP_API_BASE_URL` environment variable — **not**
> from the request's `Host`/`X-Forwarded-*` headers (trusting those would let an
> attacker replay an event signed for another host).

`BTCMAP_API_BASE_URL` **must be set to the public origin clients actually call**,
e.g.:

```
BTCMAP_API_BASE_URL=https://api.btcmap.org
```

It defaults to `http://127.0.0.1:8000` (the local dev address). If the deployed
value does not match the origin the client signs against, the `u` tags will
never match and **all NIP-98 requests fail with `401`** — even though the routes
themselves are reachable. This failure is silent: there is no startup warning,
and non-Nostr endpoints are unaffected, so a misconfigured deployment looks
healthy until someone tries to sign in with Nostr.

### Sign In with Nostr

Exchanges a NIP-98 signed event for a Bearer token. There are only BTC Map
accounts; Nostr is a link on one. If no account is linked to the signing pubkey
yet, the user is **signed up**: a BTC Map account is created with the `user`
role, a username and a random password (stored hashed, never returned), and the
key is linked to it. Subsequent sign-ins with the same key return a token for
that same account.

The username comes from the optional `profile` in the request body: the user's
signed kind-0 profile event (NIP-01). Its `name` is used, else its
`display_name`, with line breaks and runs of spaces collapsed to one space,
control and invisible formatting characters removed, then lowercased. It is
accepted only if it contains solely ASCII letters, digits and `_` (`a-z`,
`A-Z`, `0-9`, `_`) and is at most 100 characters, and only if the event is a
valid kind 0 signed by the same key. While the name is taken, `2`, `3`, `4`
and then `5` is appended, shortening the base name to stay within 100
characters. If those are all taken, the profile name is invalid, or there is no
usable profile, a random lowercase username made of words joined by `_` is
generated. The profile is ignored for keys that already have an account.

Accounts that were created without a password get a random one on their next
Nostr sign-in.

The signed event is carried on the `Authorization` header with the `Nostr`
scheme. The event must be a NIP-98 event (kind `27235`) that signs:

- `u` = `<BTCMAP_API_BASE_URL>/v4/auth/nostr`
- `method` = `POST`

within a ±60s window of the server clock. Both `u` and `method` are matched
case-sensitively. See [Server Configuration](#server-configuration-nip-98) above
for what `<BTCMAP_API_BASE_URL>` resolves to.

#### Example Request

```bash
curl -X POST https://api.btcmap.org/v4/auth/nostr \
  -H "Authorization: Nostr <base64-encoded-nip98-event>" \
  -H "Content-Type: application/json" \
  -d '{"profile": {"kind": 0, "pubkey": "…", "content": "{\"name\":\"satoshi\"}", "sig": "…", "…": "…"}}'
```

#### Request Body (optional)

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| profile | Object | No | The user's signed kind-0 profile event, used for the username at sign-up |

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Returns a Bearer token and the signing identity |
| 401  | Unauthorized - Missing/invalid NIP-98 proof, or `u`/`method`/signature/timestamp mismatch |

##### Example Response (200 OK)

```json
{
  "token": "df6cfea3-6169-40ed-945f-f8e5690a1ce7",
  "username": "exuberant_street_7342",
  "npub": "npub1..."
}
```

| Field | Type | Description |
|-------|------|-------------|
| token | String | Bearer token to send as `Authorization: Bearer <token>` on subsequent requests |
| username | String | Username of the signed-in (or newly created) account |
| npub  | String | Bech32 npub of the Nostr identity that signed in |

### Sign Out

Revokes the Bearer token that authenticates the request. Only the presented
token is revoked — other tokens belonging to the same account stay valid.
The token can come from either sign-in route (Nostr or password).

A token that is already revoked no longer authenticates, so calling this
endpoint again with it returns `401` rather than repeating the `200`.

#### Example Request

```bash
curl -X POST https://api.btcmap.org/v4/auth/signout \
  -H "Authorization: Bearer <token>"
```

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - The token was revoked |
| 401  | Unauthorized - Missing, invalid, or already-revoked token |

##### Example Response (200 OK)

```json
{
  "id": 42,
  "label": "laptop",
  "revoked_at": "2026-09-17T12:34:56.789Z"
}
```

| Field | Type | Description |
|-------|------|-------------|
| id | Number | Database id of the revoked token |
| label | String \| null | Label given to the token when it was created, if any |
| revoked_at | String | RFC 3339 timestamp of when the token was revoked |
