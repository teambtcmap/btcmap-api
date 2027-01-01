# Users REST API (v4)

This document describes the endpoints for interacting with users in REST API v4.

## Available Endpoints

- [Get Public User](#get-public-user)
- [Get User Avatar](#get-user-avatar)
- [Set My Avatar](#set-my-avatar)
- [Delete My Avatar](#delete-my-avatar)
- [Get Authenticated User](#get-authenticated-user)
- [Create User](#create-user)
- [Search Users](#search-users)
- [Update User](#update-user)
- [Create Token](#create-token)
- [Change Password](#change-password)
- [Update Username](#update-username)
- [Get Linked Nostr Identity](#get-linked-nostr-identity)
- [Link Nostr Identity](#link-nostr-identity)
- [Unlink Nostr Identity](#unlink-nostr-identity)
- [Get Linked OpenStreetMap Identity](#get-linked-openstreetmap-identity)
- [Link OpenStreetMap Identity](#link-openstreetmap-identity)
- [Unlink OpenStreetMap Identity](#unlink-openstreetmap-identity)
- [List My Place Images](#list-my-place-images)
- [List My Events](#list-my-events)
- [List My Comments](#list-my-comments)

### Get Public User

Returns the public display name and id of a user. Used to label public comments
by their `user_id`. Requires no authentication. Unknown or soft-deleted users
return `404`.

#### Example Request

```bash
curl https://api.btcmap.org/v4/users/124
```

#### Example Response (200 OK)

```json
{
  "id": 124,
  "name": "natinfosec",
  "display_name": "Nati"
}
```

| Field | Type | Description |
|-------|------|-------------|
| id    | Number | User ID |
| name  | String | Username |
| display_name | String \| null | Optional public display name; `null` when unset |

### Get User Avatar

Serves a user's profile picture as raw image bytes. Requires no
authentication. Returns `404` if the user does not exist, is soft-deleted, or
has not uploaded a profile picture. Uploaded avatars are restricted to PNG,
JPEG and WebP.

#### Example Request

```bash
curl -o avatar.png 'https://api.btcmap.org/v4/users/124/avatar'
```

#### Path Parameters

| Parameter | Type | Description |
|-----------|------|-------------|
| id | Number | **Required**. User ID. |

#### Query Parameters

| Parameter | Type | Default | Description |
|-----------|------|---------|-------------|
| w | Integer | source width | Maximum output width in pixels. Must be greater than `0`. |
| h | Integer | source height | Maximum output height in pixels. Must be greater than `0`. |

Resizing behaves like [Get Area Image](areas.md#get-area-image): bounds are
maximums, the image is never upscaled, and the original bytes are returned when
they already fit.

#### Response

| Code | Description |
|------|-------------|
| 200 | Success - Returns the image bytes with the detected `Content-Type` |
| 400 | Bad Request - `w` or `h` is `0` |
| 404 | Not Found - Unknown/deleted user, or the user has no avatar |
| 500 | Internal Server Error - Database error |

### Set My Avatar

Sets or replaces the authenticated user's profile picture. Requires a valid
Bearer token. The image is validated like place photos: base64-encoded PNG,
JPEG or WebP, at most 10 MB decoded and 20,000 px on either side. SVG is
rejected. Uploading again replaces the previous picture.

#### Example Request

```bash
curl -X PUT https://api.btcmap.org/v4/users/me/avatar \
  -H "Authorization: Bearer <your-token>" \
  -H "Content-Type: application/json" \
  -d '{"data_base64": "<base64-encoded image>"}'
```

#### Request Body

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| data_base64 | String | Yes | Base64-encoded raster image (PNG, JPEG or WebP). |

#### Response

| Code | Description |
|------|-------------|
| 200 | Success - Returns the stored avatar metadata |
| 400 | Bad Request - Invalid base64, unsupported format, or image exceeds the size/dimension limits |
| 401 | Unauthorized - Missing or invalid token |
| 500 | Internal Server Error - Database error |

##### Example Response (200 OK)

```json
{
  "user_id": 124,
  "width": 512,
  "height": 512,
  "size_bytes": 48213,
  "created_at": "2026-12-17T10:00:00.000Z"
}
```

| Field | Type | Description |
|-------|------|-------------|
| user_id | Number | Owner of the avatar |
| width | Number | Stored image width in pixels |
| height | Number | Stored image height in pixels |
| size_bytes | Number | Size of the stored bytes |
| created_at | String | RFC 3339 timestamp of when this picture was stored |

### Delete My Avatar

Removes the authenticated user's profile picture. Requires a valid Bearer
token. Subsequent [Get User Avatar](#get-user-avatar) requests return `404`.
Deleting when no avatar is set returns `404`.

#### Example Request

```bash
curl -X DELETE https://api.btcmap.org/v4/users/me/avatar \
  -H "Authorization: Bearer <your-token>"
```

#### Response

| Code | Description |
|------|-------------|
| 200 | Success - Returns the deleted avatar metadata (same shape as [Set My Avatar](#set-my-avatar)) |
| 401 | Unauthorized - Missing or invalid token |
| 404 | Not Found - No avatar is set |
| 500 | Internal Server Error - Database error |

### Get Authenticated User

Returns the currently authenticated user's information. Requires a valid Bearer token in the Authorization header.

#### Example Request

```bash
curl https://api.btcmap.org/v4/users/me \
  -H "Authorization: Bearer <your-token>"
```

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Returns user information |
| 401  | Unauthorized - Missing or invalid token |

##### Example Response (200 OK)

```json
{
  "id": 123,
  "name": "satoshi",
  "display_name": "Satoshi",
  "roles": ["user", "admin"],
  "saved_places": [{"id": 1, "name": "Bitcoin Cafe"}],
  "saved_areas": [{"id": 2, "name": "Downtown District"}],
  "geofence": [],
  "npub": "npub1...",
  "osm_id": null,
  "osm_username": null
}
```

| Field | Type | Description |
|-------|------|-------------|
| id    | Number | User ID |
| name  | String | Username |
| display_name | String \| null | Optional public display name; `null` when unset |
| roles | Array  | List of user roles (e.g., "user", "admin", "root") |
| saved_places | Array | List of saved places with `id` and `name` fields |
| saved_areas | Array | List of saved areas with `id` and `name` fields |
| geofence | Array of Numbers | Area IDs the user is restricted to when acting as an event manager. Empty means unrestricted. |
| npub  | String \| null | Bech32 npub of the linked Nostr identity, or `null` if none is linked |
| osm_id | Number \| null | Numeric OpenStreetMap user id linked to the account, or `null` |
| osm_username | String \| null | OpenStreetMap display name cached at link/login time, or `null` |

### Create User

Creates a new user account. The `name` field is optional - if not provided, a random name will be generated. New usernames may only contain ASCII letters, digits and `_` (`a-z`, `A-Z`, `0-9`, `_`) and are stored lowercased, so `John2` is saved as `john2`. Username lookups are case-insensitive.

#### Example Request

```bash
# With random generated name
curl -X POST https://api.btcmap.org/v4/users \
  -H "Content-Type: application/json" \
  -d '{"password": "SuperSecurePassword"}'

# With custom name
curl -X POST https://api.btcmap.org/v4/users \
  -H "Content-Type: application/json" \
  -d '{"name": "John_Doe2", "password": "SuperSecurePassword"}'
```

#### Request Body

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| name  | String | No | Username (`a-z`, `A-Z`, `0-9`, `_` only; stored lowercased). If not provided, a random name will be generated |
| password | String | Yes | User's password |

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - User created |
| 400  | Bad Request - Invalid input (e.g., empty password or disallowed username characters; code `invalid_input`) |
| 409  | Conflict - The name is already taken (case-insensitively; code `conflict`, message `"username already taken"`) |
| 500  | Internal Server Error - Database error |

##### Example Response (200 OK)

```json
{
  "id": 124,
  "name": "john_doe2",
  "roles": ["user"]
}
```

| Field | Type | Description |
|-------|------|-------------|
| id    | Number | User ID |
| name  | String | Username (either provided or generated) |
| roles | Array  | List of user roles (default: ["user"]) |

### Search Users

Admin and root only user lookup. Returns users whose `name` contains `query` (case-insensitive substring), ordered by name. Soft-deleted users are excluded and `%`/`_` in `query` are matched literally. An empty `query` lists users up to `limit`.

#### Example Request

```bash
curl 'https://api.btcmap.org/v4/users?query=na&limit=50' \
  -H "Authorization: Bearer <your-token>"
```

#### Query Parameters

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| query | String | Yes | Case-insensitive substring to match against usernames. An empty value lists users up to `limit`. |
| limit | Number | No | Maximum number of users to return. Defaults to 100 and must be between 1 and 1000. |

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Returns matching users (possibly empty) |
| 400  | Bad Request - `limit` is out of range |
| 401  | Unauthorized - Missing or invalid token |
| 403  | Forbidden - Caller is not an admin or root |
| 500  | Internal Server Error - Database error |

##### Example Response (200 OK)

```json
[
  {
    "id": 124,
    "name": "natinfosec",
    "display_name": "Nati",
    "roles": ["user"],
    "created_at": "2024-01-01T00:00:00Z",
    "geofence": [],
    "npub": "npub1...",
    "osm_id": 12345,
    "osm_username": "Mapper"
  }
]
```

| Field | Type | Description |
|-------|------|-------------|
| id    | Number | User ID |
| name  | String | Username |
| display_name | String \| null | Optional public display name; `null` when unset |
| roles | Array  | List of user roles |
| created_at | String | RFC 3339 creation timestamp |
| geofence | Array of Numbers | Area IDs the user is restricted to when acting as an event manager. Empty means unrestricted. |
| npub  | String | Bech32 npub of the linked Nostr identity; omitted when none is linked |
| osm_id | Number | Numeric OpenStreetMap user id; omitted when none is linked |
| osm_username | String | OpenStreetMap display name; omitted when none is linked |

### Update User

Partial update of a user's `display_name`, `roles` and/or `geofence`. All fields are optional; omitted fields are left unchanged. Returns the updated user in the same shape as [Search Users](#search-users).

Users may update their own `display_name` through this endpoint. Updating `roles` or `geofence` (on any account, including one's own) remains restricted to root and admin callers:

- **Root** may update the display name, roles (up to, but never `root`) and geofence of any non-root user, and may update its own display name and geofence, but may never change its own roles or touch another root.
- **Admin** may update the display name of any non-root, non-admin user, may add or remove `event_manager` / `area_manager` for non-admin, non-root users, and may set the geofence of any target that is not an admin or a root (including their own). Admins may update their own display name and geofence but can never change their own roles.
- **Regular users** may update only their own `display_name`.

#### Example Request

```bash
curl -X PATCH https://api.btcmap.org/v4/users/124 \
  -H "Authorization: Bearer <your-token>" \
  -H "Content-Type: application/json" \
  -d '{"display_name": "Nati", "roles": ["user", "event_manager"], "geofence": [3, 7]}'
```

#### Request Body

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| display_name | String \| null | No | Display name shown publicly. `null` clears it; omit to leave it untouched. |
| roles | Array of Strings | No | Replacement role set. Omit to leave roles untouched. |
| geofence | Array of Numbers | No | Replacement geofence (area IDs). Omit to leave the geofence untouched. |

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Returns the updated user |
| 400  | Bad Request - Neither field provided, or an unknown role |
| 401  | Unauthorized - Missing or invalid token |
| 403  | Forbidden - Caller is not allowed to make this change |
| 404  | Not Found - No user with the given id |
| 500  | Internal Server Error - Database error |

##### Example Response (200 OK)

```json
{
  "id": 124,
  "name": "natinfosec",
  "display_name": "Nati",
  "roles": ["user", "event_manager"],
  "created_at": "2024-01-01T00:00:00Z",
  "geofence": [3, 7],
  "npub": "npub1...",
  "osm_id": 12345,
  "osm_username": "Mapper"
}
```

| Field | Type | Description |
|-------|------|-------------|
| id    | Number | User ID |
| name  | String | Username |
| display_name | String \| null | Updated public display name; `null` when unset |
| roles | Array  | Updated list of user roles |
| created_at | String | RFC 3339 creation timestamp |
| geofence | Array of Numbers | Updated area IDs the user is restricted to when acting as an event manager. Empty means unrestricted. |
| npub  | String | Bech32 npub of the linked Nostr identity; omitted when none is linked |
| osm_id | Number | Numeric OpenStreetMap user id; omitted when none is linked |
| osm_username | String | OpenStreetMap display name; omitted when none is linked |

### Create Token

Creates a new authentication token for the user. Authenticates with the user's password in the JSON request body, which accepts the full UTF-8 password alphabet. Older clients may still send the password in the `Authorization: Bearer <password>` header; that legacy form is accepted when the body has no `password` field, but is limited to ASCII passwords and cannot represent every password a browser or API client can set. The `{username}` path segment is matched case-insensitively.

#### Example Request

```bash
curl -X POST https://api.btcmap.org/v4/users/satoshi/tokens \
  -H "Content-Type: application/json" \
  -d '{"password": "YourPassword", "label": "my-device"}'
```

#### Request Body

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| password | String | Yes | The account password |
| label | String | No | Label for the token (e.g., "my-device", "mobile") |

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Token created |
| 401  | Unauthorized - Invalid credentials |
| 500  | Internal Server Error - Database error |

##### Example Response (200 OK)

```json
{
  "token": "550e8400-e29b-41d4-a716-446655440000",
  "user": {
    "id": 124,
    "name": "satoshi",
    "roles": ["user"],
    "saved_places": [{"id": 1, "name": "Bitcoin Cafe"}],
    "saved_areas": [{"id": 2, "name": "Downtown District"}],
    "geofence": [],
    "npub": null,
    "osm_id": null,
    "osm_username": null
  }
}
```

| Field | Type | Description |
|-------|------|-------------|
| token | String | New authentication token (UUID v4) |
| user | Object | Authenticated user (same shape as [Get Authenticated User](#get-authenticated-user)) |

### Change Password

Changes the authenticated user's password. Requires a valid Bearer token.

#### Example Request

```bash
curl -X PUT https://api.btcmap.org/v4/users/me/password \
  -H "Authorization: Bearer <your-token>" \
  -H "Content-Type: application/json" \
  -d '{"old_password": "oldPassword123", "new_password": "newSecurePassword456"}'
```

#### Request Body

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| old_password | String | Yes | User's current password |
| new_password | String | Yes | New password to set |

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Password changed |
| 400  | Bad Request - Invalid old password or input error |
| 401  | Unauthorized - Missing or invalid token |
| 500  | Internal Server Error - Database error |

##### Example Response (200 OK)

```json
{}
```

### Update Username

Updates the authenticated user's username. Requires a valid Bearer token. The new username may only contain ASCII letters, digits and `_` (`a-z`, `A-Z`, `0-9`, `_`) and is stored lowercased, so `NewSatoshi2` becomes `newsatoshi2`.

#### Example Request

```bash
curl -X PUT https://api.btcmap.org/v4/users/me/username \
  -H "Authorization: Bearer <your-token>" \
  -H "Content-Type: application/json" \
  -d '{"username": "New_Satoshi2"}'
```

#### Request Body

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| username | String | Yes | New username to set (`a-z`, `A-Z`, `0-9`, `_` only; stored lowercased) |

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Username updated |
| 400  | Bad Request - Disallowed username characters (code `invalid_input`) |
| 401  | Unauthorized - Missing or invalid token |
| 409  | Conflict - The name is already taken (case-insensitively; code `conflict`, message `"username already taken"`) |
| 500  | Internal Server Error - Database error |

##### Example Response (200 OK)

Returns the authenticated user (same shape as [Get Authenticated User](#get-authenticated-user)). Note that `saved_places` and `saved_areas` are always returned empty here.

```json
{
  "id": 124,
  "name": "new_satoshi2",
  "roles": ["user"],
  "saved_places": [],
  "saved_areas": [],
  "geofence": [],
  "npub": null,
  "osm_id": null,
  "osm_username": null
}
```

| Field | Type | Description |
|-------|------|-------------|
| id    | Number | User ID |
| name  | String | Updated username |
| roles | Array  | List of user roles |
| saved_places | Array | Always empty on this endpoint |
| saved_areas | Array | Always empty on this endpoint |
| geofence | Array of Numbers | Area IDs the user is restricted to when acting as an event manager. Empty means unrestricted. |
| npub  | String \| null | Bech32 npub of the linked Nostr identity, or `null` if none is linked |
| osm_id | Number \| null | Numeric OpenStreetMap user id linked to the account, or `null` |
| osm_username | String \| null | OpenStreetMap display name cached at link/login time, or `null` |

### Get Linked Nostr Identity

Returns the Nostr pubkey currently linked to the authenticated account, or `null` if none is linked. Requires a valid Bearer token. This is the same `npub` exposed on [Get Authenticated User](#get-authenticated-user), offered as a dedicated sub-resource so a client can poll just the link state.

#### Example Request

```bash
curl https://api.btcmap.org/v4/users/me/nostr \
  -H "Authorization: Bearer <your-token>"
```

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Returns the linked npub (or null) |
| 401  | Unauthorized - Missing or invalid token |

##### Example Response (200 OK)

```json
{
  "npub": "npub1..."
}
```

| Field | Type | Description |
|-------|------|-------------|
| npub  | String \| null | Bech32 npub of the linked Nostr identity, or `null` if none is linked |

### Link Nostr Identity

Links (or replaces) the Nostr pubkey on the authenticated account. This requires **two** credentials at once:

- `Authorization: Bearer <token>` — identifies the account being modified.
- `X-Nostr-Authorization: Nostr <base64-event>` — a NIP-98 event proving control of the pubkey being linked.

The two cannot share the `Authorization` header, so the NIP-98 proof is carried on the dedicated `X-Nostr-Authorization` header. The request body is empty. The proof event must sign `u = <api-base-url>/v4/users/me/nostr` with method `PUT` (the `u`/`method` are matched against the server's configured base URL and the actual request method — both are case-sensitive).

Here `<api-base-url>` is the server's configured `BTCMAP_API_BASE_URL`, not the host from the request headers. See [Server Configuration (NIP-98)](auth.md#server-configuration-nip-98) for why this must match the public origin.

#### Example Request

```bash
curl -X PUT https://api.btcmap.org/v4/users/me/nostr \
  -H "Authorization: Bearer <your-token>" \
  -H "X-Nostr-Authorization: Nostr <base64-encoded-nip98-event>"
```

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Pubkey linked (or already linked to this account) |
| 400  | Bad Request - The npub is already linked to a different account |
| 401  | Unauthorized - Missing/invalid Bearer token, or missing/invalid NIP-98 proof |
| 500  | Internal Server Error - Database error |

##### Example Response (200 OK)

```json
{
  "npub": "npub1..."
}
```

| Field | Type | Description |
|-------|------|-------------|
| npub  | String | Bech32 npub now linked to the account |

### Unlink Nostr Identity

Clears the Nostr pubkey linked to the authenticated account. Requires a valid Bearer token only — removing your own link needs no NIP-98 proof. Idempotent: succeeds with `npub: null` even if nothing was linked.

#### Example Request

```bash
curl -X DELETE https://api.btcmap.org/v4/users/me/nostr \
  -H "Authorization: Bearer <your-token>"
```

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Link cleared (or already absent) |
| 401  | Unauthorized - Missing or invalid token |
| 500  | Internal Server Error - Database error |

##### Example Response (200 OK)

```json
{
  "npub": null
}
```

| Field | Type | Description |
|-------|------|-------------|
| npub  | null | Always `null` after unlinking |

### Get Linked OpenStreetMap Identity

Returns the OpenStreetMap identity currently linked to the authenticated
account. Requires a valid Bearer token. Both fields are `null` when no OSM
account is linked.

#### Example Request

```bash
curl https://api.btcmap.org/v4/users/me/osm \
  -H "Authorization: Bearer <your-token>"
```

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Returns the linked OSM identity (or nulls) |
| 401  | Unauthorized - Missing or invalid token |

##### Example Response (200 OK)

```json
{
  "osm_id": 12345,
  "osm_username": "Mapper"
}
```

| Field | Type | Description |
|-------|------|-------------|
| osm_id | Number \| null | Numeric OpenStreetMap user id, or `null` |
| osm_username | String \| null | OpenStreetMap display name cached at link/login time, or `null` |

### Link OpenStreetMap Identity

Links (or replaces) the OpenStreetMap account on the authenticated BTC Map
account. Requires a valid Bearer token to identify the BTC Map account and an
OSM OAuth authorization code in the body to prove control of the OSM account.
The client obtains the code by sending the user's browser to the URL from
[Get OpenStreetMap Authorization URL](auth.md#get-openstreetmap-authorization-url)
and handling the redirect back to its registered redirect URI.

If the OSM account is already linked to a different BTC Map account, returns
`400` and leaves both accounts unchanged. Re-linking the OSM account already
owned by this account is idempotent and refreshes the cached display name.

#### Example Request

```bash
curl -X PUT https://api.btcmap.org/v4/users/me/osm \
  -H "Authorization: Bearer <your-token>" \
  -H "Content-Type: application/json" \
  -d '{"code": "authorization-code", "redirect_uri": "https://app.btcmap.org/osm/callback"}'
```

#### Request Body

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| code | String | Yes | Authorization code returned by OpenStreetMap |
| redirect_uri | String | No | Redirect URI used in the authorization request; defaults to the server's configured OSM redirect URI |
| code_verifier | String | No | PKCE verifier matching the authorization request, when PKCE was used |

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Returns the linked OSM identity |
| 400  | Bad Request - The OSM account is already linked to another account, invalid/expired code, or missing redirect URI |
| 401  | Unauthorized - Missing or invalid Bearer token |
| 500  | Internal Server Error - OSM OAuth is not configured or the upstream OSM request failed |

##### Example Response (200 OK)

```json
{
  "osm_id": 12345,
  "osm_username": "Mapper",
  "osm_access_token": "osm-oauth-access-token"
}
```

| Field | Type | Description |
|-------|------|-------------|
| osm_id | Number | Numeric OpenStreetMap user id now linked to the account |
| osm_username | String \| null | OpenStreetMap display name cached at link time |
| osm_access_token | String | OSM OAuth access token for direct OSM edits. Returned once by this endpoint; the API does not store it. Present only when the link flow requested the `write_api` scope |

### Unlink OpenStreetMap Identity

Clears the OpenStreetMap account linked to the authenticated account. Requires
only a valid Bearer token. Idempotent: succeeds with `null` fields even if
nothing was linked.

#### Example Request

```bash
curl -X DELETE https://api.btcmap.org/v4/users/me/osm \
  -H "Authorization: Bearer <your-token>"
```

#### Response

| Code | Description |
|------|-------------|
| 200  | Success - Link cleared (or already absent) |
| 401  | Unauthorized - Missing or invalid token |
| 500  | Internal Server Error - Database error |

##### Example Response (200 OK)

```json
{
  "osm_id": null,
  "osm_username": null
}
```

| Field | Type | Description |
|-------|------|-------------|
| osm_id | null | Always `null` after unlinking |
| osm_username | null | Always `null` after unlinking |

### List My Place Images

Returns the place images uploaded by the authenticated user, across all places,
newest first. Requires a valid Bearer token. Use it to find an accidentally
uploaded photo and delete it via [Delete Place Image](place-images.md#delete-place-image).

#### Example Request

```bash
curl https://api.btcmap.org/v4/users/me/place-images \
  -H "Authorization: Bearer <your-token>"
```

#### Response

Returns an array of place image items. See
[List My Place Images](place-images.md#list-my-place-images) in the Place Images
documentation for the response shape and errors.

| Code | Description |
|------|-------------|
| 200  | Success - Returns the user's uploaded images (possibly empty) |
| 401  | Unauthorized - Missing or invalid token |
| 500  | Internal Server Error - Database error |

### List My Events

Returns the events submitted by the authenticated user, across all review
statuses, newest first. Requires a valid Bearer token. Use it to track the
`pending`/`live`/`rejected` state of submissions.

#### Example Request

```bash
curl https://api.btcmap.org/v4/users/me/events \
  -H "Authorization: Bearer <your-token>"
```

#### Response

Returns an array of event items. See
[Get My Submitted Events](events.md#get-my-submitted-events) in the Events
documentation for the response shape and errors.

| Code | Description |
|------|-------------|
| 200  | Success - Returns the user's submitted events (possibly empty) |
| 401  | Unauthorized - Missing or invalid token |
| 500  | Internal Server Error - Database error |

### List My Comments

Returns all comments posted by the authenticated user, including anonymous
ones. Supports `updated_since`, `limit` and `include_deleted` like the public
comment sync endpoint. Comments awaiting payment confirmation are omitted.
Requires a valid Bearer token.

#### Example Request

```bash
curl https://api.btcmap.org/v4/users/me/comments \
  -H "Authorization: Bearer <your-token>"
```

#### Response

Returns an array of [place comment items](place-comments.md).

| Code | Description |
|------|-------------|
| 200  | Success - Returns the user's comments (possibly empty) |
| 401  | Unauthorized - Missing or invalid token |
| 500  | Internal Server Error - Database error |