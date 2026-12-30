# Place Submissions REST API (v4)

A place submission is a record that proposes adding a new merchant to BTC Map. Submissions are reviewed by editors before they become regular places.

Submissions produced by external import sources (e.g. `square`, `coinos`) flow through the [`submit_place`](../../rpc/import/submit_place.md) RPC. Submissions produced directly by signed-in BTC Map users flow through the REST endpoint described on this page. Both flavours land in the same `place_submission` table; the REST endpoint always tags the source as `origin: "user"`.

## Available Endpoints

- [Get Place Submissions](#get-place-submissions)
- [Get My Place Submissions](#get-my-place-submissions)
- [Submit a Place](#submit-a-place)
- [Edit a Place Submission](#edit-a-place-submission)
- [List Place Submission Comments](#list-place-submission-comments)
- [Add a Place Submission Comment](#add-a-place-submission-comment)
- [Edit a Place Submission Comment](#edit-a-place-submission-comment)
- [Delete a Place Submission Comment](#delete-a-place-submission-comment)

## Get Place Submissions

```bash
curl 'https://api.btcmap.org/v4/place-submissions'
```

Returns all place submissions, including open, closed, revoked and soft-deleted rows, ordered by `updated_at` (newest first) and then by `id` (descending). Use this endpoint to inspect both REST and RPC submissions — there is no filter to distinguish between them.

#### Query Parameters

| Parameter | Type    | Example        | Default | Description                                                                                              |
|-----------|---------|----------------|---------|----------------------------------------------------------------------------------------------------------|
| `source`  | String  | `square`       | -       | Optional. Filter by `origin` (e.g. `square`, `coinos`, `user`).                                          |
| `days`    | Integer | `7`            | -       | Optional. Only return submissions created within the last `days` days. Must be `1 <= days <= 3650`.      |
| `revoked` | Boolean | `true`         | -       | Optional. Filter by revoked state: `true` returns only revoked submissions, `false` only non-revoked ones. |
| `area`    | String  | `germany`      | -       | Optional. Filter to submissions inside one area, given as an area ID or URL alias.                        |
| `areas`   | String  | `1,2,user`     | -       | Optional. Comma-separated area IDs or URL aliases. A submission is returned if it falls inside any area. |
| `area_ids`| String  | `1,2`          | -       | Alias for `areas`.                                                                                       |

#### Response

```json
[
  {
    "id": 18108,
    "origin": "square",
    "external_id": "LV1DBWP3XAD0F",
    "lat": 40.0429202,
    "lon": -76.3631632,
    "category": "beauty_and_barber_shops",
    "name": "Vibrissae LLC",
    "extra_fields": {
      "address": "101 Rohrerstown Rd Ste 141 Lancaster PA 17603-2274 US",
      "description": "Spa inspired pet grooming...",
      "opening_hours": "Mo,We,Th,Fr 10:00-18:00; Tu 10:00-17:00; Sa 10:00-16:00; Su 09:00-17:00",
      "icon_url": "https://square-web-production-f.squarecdn.com/files/.../original.jpeg",
      "last_updated": "2026-08-25T02:25:48.649336835Z"
    },
    "ticket_url": "https://gitea.btcmap.org/teambtcmap/btcmap-data/issues/24272",
    "revoked": false,
    "submitted_by": 7,
    "created_at": "2026-08-25T02:25:35.917Z",
    "updated_at": "2026-08-25T02:35:01.334Z"
  }
]
```

| Field           | Type                | Description                                                                                                  |
|-----------------|---------------------|--------------------------------------------------------------------------------------------------------------|
| `id`            | Number              | Unique identifier of the submission.                                                                          |
| `origin`        | String              | Name of the import source that produced the submission. `user` for submissions created via this REST endpoint; `square`, `coinos`, `btcpayserver`, etc. for submissions created via the RPC. |
| `external_id`   | String              | Source-system identifier for the merchant; unique per `origin`. Always populated for RPC submissions (the source system picks it). REST submissions always have a synthetic value and clients should ignore it.                                                       |
| `lat`           | Number              | Latitude of the proposed place.                                                                              |
| `lon`           | Number              | Longitude of the proposed place.                                                                              |
| `category`      | String              | OSM-style category for the place (e.g. `cafe`, `restaurant`, `bar_club_lounge`).                             |
| `name`          | String              | Display name of the proposed place.                                                                          |
| `extra_fields`  | Object (string→any) | Free-form, source-specific metadata (address, opening hours, icon URL, etc.).                              |
| `ticket_url`    | String or null      | Human-readable URL of the review ticket (e.g. the Gitea issue page) tracking the submission, or `null` if no ticket has been created. Internally the DB stores the Gitea API URL (`…/api/v1/repos/owner/repo/issues/N`); the `/api/v1/repos` segment is stripped on the way out so clients receive a link that opens the issue page in a browser. |
| `revoked`       | Boolean             | `true` if the source has retracted the submission.                                                           |
| `revocation_processed` | Boolean      | `true` once the revocation has been processed: set by the Gitea sync when it finishes the ticket, or by an editor who handled it manually. Defaults to `false`. |
| `osm_id`        | String or null      | Linked OpenStreetMap element in `<type>:<id>` format, e.g. `node:333`; omitted when not set.                 |
| `submitted_by`  | Number or null      | `id` of the user who originally created the submission. REST submissions always carry a value here (the authenticated caller); RPC submissions from external import sources may have `null` for legacy rows. |
| `created_at`    | ISO 8601 datetime   | When the submission was first received.                                                                      |
| `updated_at`    | ISO 8601 datetime   | When the submission was last updated.                                                                        |
| `closed_at`     | ISO 8601 datetime   | When the submission was closed. Omitted while the submission is still open.                                  |
| `deleted_at`    | ISO 8601 datetime   | When the submission was soft-deleted. Omitted while the submission is still open.                            |

#### Special Behavior

- All review states are returned; check `closed_at`, `revoked` and `deleted_at` for the state of each row.
- Area filters match submissions by their `lat`/`lon` using the area polygon, not by a precomputed association. An unknown area ID or alias returns `404`.
- The endpoint is public (no auth required).
- The list is unsorted with respect to submission source. Use `?source=...` to filter to a single origin.

#### Examples

##### Fetch All Submissions

```bash
curl --request GET 'https://api.btcmap.org/v4/place-submissions' | jq
```

##### Filter by Source

```bash
curl --request GET 'https://api.btcmap.org/v4/place-submissions?source=user' | jq
```

Returns only submissions produced by signed-in BTC Map users (i.e. via this REST endpoint). Replace `user` with `square` or any other RPC origin to filter further.

##### Filter by Creation Date and Area

```bash
curl --request GET 'https://api.btcmap.org/v4/place-submissions?days=7&areas=1,2' | jq
```

Returns submissions created in the last 7 days that fall inside area `1` or area `2`.

##### Filter by Revoked State

```bash
curl --request GET 'https://api.btcmap.org/v4/place-submissions?revoked=true' | jq
```

##### Empty Result

```bash
curl --request GET 'https://api.btcmap.org/v4/place-submissions?source=does_not_exist'
```

Returns `[]` when the source is unknown or has no submissions.

##### Error Responses

| Status | Meaning                                                                    |
|--------|----------------------------------------------------------------------------|
| `400`  | `days` outside `[1, 3650]`.                                                |
| `404`  | One of the requested areas does not exist.                                 |
| `500`  | Database error. Contact the BTC Map team if this persists.                 |

## Get My Place Submissions

```bash
curl 'https://api.btcmap.org/v4/users/me/place-submissions' \
  --header 'Authorization: Bearer <token>'
```

Lists every non-deleted place submission created by the authenticated user,
newest first, across all review states — including closed and revoked ones —
so they can track the outcome of submissions made through
[Submit a Place](#submit-a-place). Requires a Bearer token.

#### Response

Returns an array of place submission objects with the same fields as
[Get Place Submissions](#get-place-submissions). Unlike the public list,
soft-deleted submissions are excluded; check `closed_at` and `revoked` for
their state.

| Status | Description |
|--------|-------------|
| `200`  | Success - Returns the caller's submissions (possibly empty). |
| `401`  | Missing or invalid Bearer token. |
| `500`  | Internal Server Error - Database error. |

#### Example

```bash
curl --request GET 'https://api.btcmap.org/v4/users/me/place-submissions' \
  --header "Authorization: Bearer $ACCESS_TOKEN" | jq
```

## Submit a Place

Most BTC Map locations are sourced from [OpenStreetMap](https://www.openstreetmap.org/about). However, instant mass-importing data into OSM is impossible due to its [lengthy](https://wiki.openstreetmap.org/wiki/Import), uncertain approval process.

Signed-in BTC Map users can use this endpoint to add a place directly without waiting for the OSM merge pipeline. Editors will review the submission and, if approved, merge it into OSM. This endpoint is the user-facing counterpart of the [`submit_place`](../../rpc/import/submit_place.md) RPC and is restricted to the `user` origin — external import sources should keep using the RPC.

### Authentication

Requires a Bearer token obtained from the [Auth](auth.md) endpoint. The token does not need any special role; any signed-in user can submit a place.

Each call creates a fresh submission. If you want to edit a submission you already filed, file a new one — the REST endpoint does not patch previous submissions in place. To revoke a submission, use [`revoke_submitted_place`](../../rpc/import/revoke_submitted_place.md) instead.

### Request

```bash
curl --request POST \
     --url 'https://api.btcmap.org/v4/place-submissions' \
     --header "Authorization: Bearer $ACCESS_TOKEN" \
     --header 'Content-Type: application/json' \
     --data '{
       "lat": 18.2649,
       "lon": 98.5013,
       "category": "cafe",
       "name": "Satoshi Cafe",
       "extra_fields": {
         "website": "https://example.com"
       }
     }'
```

#### Request Body

| Field          | Type                | Required | Description                                                                                              |
|----------------|---------------------|----------|----------------------------------------------------------------------------------------------------------|
| `lat`          | Number              | Yes      | Latitude of the merchant. Must be between -90 and 90.                                                   |
| `lon`          | Number              | Yes      | Longitude of the merchant. Must be between -180 and 180.                                                |
| `category`     | String              | Yes      | OSM-style category for the place (e.g. `cafe`, `restaurant`, `bar_club_lounge`).                       |
| `name`         | String              | Yes      | Display name of the merchant.                                                                            |
| `extra_fields` | Object (string→any) | No       | Free-form additional fields (address, opening hours, icon URL, etc.). See the [Places](places.md#field-selection) docs for the supported fields; custom fields are also allowed. |

### Response

```json
{
  "id": 18108,
  "origin": "user"
}
```

| Field    | Type   | Description                                                                                  |
|----------|--------|----------------------------------------------------------------------------------------------|
| `id`     | Number | Unique identifier of the newly created submission. Use it to look the row up via the [Get Place Submissions](#get-place-submissions) endpoint. |
| `origin` | String | Always `"user"` for this endpoint.                                                           |

The created submission appears in [Get Place Submissions](#get-place-submissions) until it is deleted; once closed or revoked it remains returned with the corresponding state fields populated.

### Error Responses

| Status | Meaning                                                                                                          |
|--------|------------------------------------------------------------------------------------------------------------------|
| 400    | One or more fields are invalid (e.g. `lat` outside [-90, 90], empty `category`/`name`).                          |
| 401    | Missing or invalid Bearer token.                                                                                  |
| 500    | Database error. Contact the BTC Map team if this persists.                                                       |

## Edit a Place Submission

```bash
curl --request PATCH \
     --url 'https://api.btcmap.org/v4/place-submissions/18108' \
     --header "Authorization: Bearer $ACCESS_TOKEN" \
     --header 'Content-Type: application/json' \
     --data '{
       "revoked": true,
       "revocation_processed": true
     }'
```

Partially updates an existing submission and returns the updated object. Only
admins and roots may call this endpoint. Omitted fields are left unchanged.
`ticket_url`, `closed_at` and `deleted_at` accept `null` to clear them.

### Request Body

| Field                  | Type                | Required | Description                                                                                   |
|------------------------|---------------------|----------|-----------------------------------------------------------------------------------------------|
| `lat`                  | Number              | No       | Latitude of the proposed place. Must be between -90 and 90.                                    |
| `lon`                  | Number              | No       | Longitude of the proposed place. Must be between -180 and 180.                                 |
| `category`             | String              | No       | OSM-style category for the place. Cannot be empty.                                             |
| `name`                 | String              | No       | Display name of the proposed place. Cannot be empty.                                           |
| `extra_fields`         | Object (string→any) | No       | Replace the free-form metadata object.                                                          |
| `ticket_url`           | String or null      | No       | Set or clear the review ticket URL.                                                            |
| `revoked`              | Boolean             | No       | Set whether the source has retracted the submission.                                           |
| `revocation_processed` | Boolean             | No       | Set whether the revocation has been processed (to skip or finish manual handling).              |
| `osm_id`               | String or null      | No       | Set or clear the linked OSM element in `<type>:<id>` format, e.g. `node:333`.                  |
| `closed_at`            | ISO 8601 or null    | No       | Set or clear when the submission was closed.                                                   |
| `deleted_at`           | ISO 8601 or null    | No       | Set or clear when the submission was soft-deleted.                                             |

At least one field must be supplied.

### Error Responses

| Status | Meaning                                                       |
|--------|---------------------------------------------------------------|
| 400    | Missing fields, invalid values or a malformed datetime.       |
| 401    | Missing or invalid Bearer token.                              |
| 403    | Caller is not an admin or root.                               |
| 404    | Submission not found.                                         |
| 500    | Database error. Contact the BTC Map team if this persists.    |

## List Place Submission Comments

```bash
curl 'https://api.btcmap.org/v4/place-submissions/18108/comments'
```

Returns all non-deleted comments attached to a place submission, ordered oldest
first. Public endpoint; no authentication is required.

#### Response

```json
[
  {
    "id": 1,
    "place_submission_id": 18108,
    "user_id": 7,
    "text": "I verified this address on the map.",
    "created_at": "2026-08-25T02:30:00.000Z",
    "updated_at": "2026-08-25T02:30:00.000Z"
  }
]
```

| Field                  | Type              | Description                                              |
|------------------------|-------------------|----------------------------------------------------------|
| `id`                   | Number            | Unique identifier of the comment.                        |
| `place_submission_id`  | Number            | `id` of the submission the comment belongs to.           |
| `user_id`              | Number            | `id` of the authenticated user who wrote the comment.    |
| `text`                 | String            | Comment body.                                            |
| `created_at`           | ISO 8601 datetime | When the comment was created.                            |
| `updated_at`           | ISO 8601 datetime | When the comment was last updated.                       |
| `deleted_at`           | ISO 8601 datetime | Present only when a soft-deleted comment is returned.    |

#### Error Responses

| Status | Meaning                                                    |
|--------|------------------------------------------------------------|
| `404`  | The place submission does not exist.                       |
| `500`  | Database error. Contact the BTC Map team if this persists. |

## Add a Place Submission Comment

```bash
curl --request POST \
     --url 'https://api.btcmap.org/v4/place-submissions/18108/comments' \
     --header "Authorization: Bearer $ACCESS_TOKEN" \
     --header 'Content-Type: application/json' \
     --data '{"comment": "I verified this address on the map."}'
```

Adds a comment to a place submission and returns the created comment with the
same fields as [List Place Submission Comments](#list-place-submission-comments).
Requires a Bearer token; every authenticated user may comment regardless of
role. Comments are attributed to the caller via `user_id`.

#### Request Body

| Field     | Type   | Required | Description                                       |
|-----------|--------|----------|---------------------------------------------------|
| `comment` | String | Yes      | Comment text. Cannot be empty or exceed 2000 characters. |

#### Error Responses

| Status | Meaning                                                        |
|--------|----------------------------------------------------------------|
| `400`  | Comment is empty or too long.                                  |
| `401`  | Missing or invalid Bearer token.                               |
| `404`  | The place submission does not exist.                           |
| `500`  | Database error. Contact the BTC Map team if this persists.    |

## Edit a Place Submission Comment

```bash
curl --request PATCH \
     --url 'https://api.btcmap.org/v4/place-submissions/18108/comments/1' \
     --header "Authorization: Bearer $ACCESS_TOKEN" \
     --header 'Content-Type: application/json' \
     --data '{"comment": "Updated comment."}'
```

Edits the caller's own comment and returns the updated comment. Requires a
Bearer token for the comment's author.

#### Request Body

| Field     | Type   | Required | Description                                  |
|-----------|--------|----------|----------------------------------------------|
| `comment` | String | Yes      | Replacement comment text. Cannot be empty or exceed 2000 characters. |

#### Error Responses

| Status | Meaning                                                              |
|--------|----------------------------------------------------------------------|
| `400`  | Comment is empty or too long.                                        |
| `401`  | Missing or invalid Bearer token.                                     |
| `404`  | Submission/comment not found, comment is deleted, or not authored by caller. |
| `500`  | Database error. Contact the BTC Map team if this persists.          |

## Delete a Place Submission Comment

```bash
curl --request DELETE \
     --url 'https://api.btcmap.org/v4/place-submissions/18108/comments/1' \
     --header "Authorization: Bearer $ACCESS_TOKEN"
```

Soft-deletes a comment and returns it with `deleted_at` set. The author may
delete their own comment; `admin`, `root` and `area_manager` users may moderate
comments authored by others, provided the submission falls inside their
geofence when one is set.

#### Error Responses

| Status | Meaning                                                              |
|--------|----------------------------------------------------------------------|
| `401`  | Missing or invalid Bearer token.                                     |
| `403`  | Moderator is outside their geofence.                                 |
| `404`  | Submission/comment not found, already deleted, or belongs to another user and the caller is not a moderator. |
| `500`  | Database error. Contact the BTC Map team if this persists.          |
