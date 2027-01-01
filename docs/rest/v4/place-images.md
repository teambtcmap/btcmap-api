# Place Images REST API (v4)

A place image is a photo attached to a place. There are two producers:

- Optional photo evidence on [Place Reports](place-reports.md), stored against
  the place with `type = "report"`.
- Direct uploads from signed-in users, described on this page and stored with
  `type = "user"`.

The store is place-scoped: a place can have many images, and further `type`
values may be added later. When the uploader is known (both of the producers
above), their user ID is recorded in `created_by` and their account is exposed
as the nested `author` object. Images live in `image.db` and user accounts in
`main.db`, so `author` is resolved separately from the image row.

Images live in the `image.db` `place` table and are served publicly.

## Available Endpoints

- [List Place Images](#list-place-images)
- [List My Place Images](#list-my-place-images)
- [List Recent Place Images](#list-recent-place-images)
- [Add Place Image](#add-place-image)
- [Get Place Image](#get-place-image)
- [Get Primary Place Image](#get-primary-place-image)
- [Delete Place Image](#delete-place-image)
- [Reorder Place Images](#reorder-place-images)

### List Place Images

Returns metadata for the images attached to a place — no bytes. Images an
admin has ordered come first, in `position` order (see
[Reorder Place Images](#reorder-place-images)); the rest follow newest first.

```bash
curl 'https://api.btcmap.org/v4/places/42/images'
```

#### Path Parameters

| Parameter | Type   | Example                   | Description                                                              |
|-----------|--------|---------------------------|--------------------------------------------------------------------------|
| `id`      | String | `42` or `node:1234567890` | **Required**. Place ID (numeric) or an OSM reference (`node:…`, `way:…`, `relation:…`). |

#### Query Parameters

| Parameter | Type   | Example  | Default | Description                                                                              |
|-----------|--------|----------|---------|------------------------------------------------------------------------------------------|
| `type`    | String | `user`   | -       | Optional filter. When omitted, images of every type for the place are returned. Common values are `user` (direct uploads) and `report` (report evidence). |

#### Response

```json
[
  {
    "id": 3,
    "place_id": 42,
    "type": "user",
    "width": 1024,
    "height": 768,
    "size_bytes": 184320,
    "created_at": "2026-10-01T04:22:53.706Z",
    "created_by": 17,
    "author": { "id": 17, "name": "satoshi" },
    "position": 0
  }
]
```

| Field        | Type   | Description                                                                                  |
|--------------|--------|----------------------------------------------------------------------------------------------|
| `id`         | Number | Unique identifier of the image. Use it to fetch the bytes from [Get Place Image](#get-place-image). |
| `place_id`   | Number | Database ID of the place the image is attached to.                                            |
| `type`       | String | Image type, e.g. `user` or `report`.                                                          |
| `width`      | Number | Image width in pixels.                                                                        |
| `height`     | Number | Image height in pixels.                                                                       |
| `size_bytes` | Number | Size of the stored bytes.                                                                     |
| `created_at` | String | RFC 3339 timestamp of when the image was stored.                                              |
| `created_by` | Number | Optional. ID of the signed-in user who uploaded the image, omitted when unknown.               |
| `author`     | Object | Optional. Uploader as `{ "id": Number, "name": String }`, omitted when unknown. `created_by` is kept for backwards compatibility; prefer `author` in new clients. |
| `position`   | Number | Optional. Display slot from `0`, set by [Reorder Place Images](#reorder-place-images). Omitted for images never ordered. |

The response is an empty array when the place has no images.

### List My Place Images

Returns metadata for the images uploaded by the authenticated user, across all
places, newest first. Use it to find an accidentally uploaded photo and build
the [Delete Place Image](#delete-place-image) URL from its `place_id` and `id`.

#### Authentication

Requires a Bearer token obtained from the [Auth](auth.md) endpoint.

#### Request

```bash
curl 'https://api.btcmap.org/v4/users/me/place-images' \
  -H "Authorization: Bearer $ACCESS_TOKEN"
```

#### Response

An array of place image items in the same shape as
[List Place Images](#list-place-images), e.g.:

```json
[
  {
    "id": 4,
    "place_id": 42,
    "type": "user",
    "width": 1024,
    "height": 768,
    "size_bytes": 184320,
    "created_at": "2026-10-01T04:22:53.706Z",
    "created_by": 17,
    "author": { "id": 17, "name": "satoshi" }
  }
]
```

The response is an empty array when the user has not uploaded any images.

#### Errors

| Status | Meaning                                        |
|--------|------------------------------------------------|
| 401    | Missing or invalid Bearer token.               |
| 500    | Database error. Contact the BTC Map team.      |

### List Recent Place Images

Returns metadata for the most recently added place images across every place,
newest first. Intended for moderation, so reviewers can watch new uploads as they
come in. Restricted to `admin` and `root` users; regular users list their own
uploads with [List My Place Images](#list-my-place-images).

#### Authentication

Requires a Bearer token belonging to a user with the `admin` or `root` role.

#### Query Parameters

| Parameter | Type    | Example | Default | Description                                                          |
|-----------|---------|---------|---------|----------------------------------------------------------------------|
| `limit`   | Integer | `20`    | `100`   | Maximum number of images to return. Must be between `1` and `1000`.  |

#### Request

```bash
curl 'https://api.btcmap.org/v4/place-images?limit=20' \
  -H "Authorization: Bearer $ACCESS_TOKEN"
```

#### Response

An array of place image items in the same shape as
[List Place Images](#list-place-images), newest first, capped at `limit`:

```json
[
  {
    "id": 4,
    "place_id": 42,
    "type": "user",
    "width": 1024,
    "height": 768,
    "size_bytes": 184320,
    "created_at": "2026-10-01T04:22:53.706Z",
    "created_by": 17,
    "author": { "id": 17, "name": "satoshi" }
  }
]
```

The response is an empty array when there are no images.

#### Errors

| Status | Meaning                                                        |
|--------|----------------------------------------------------------------|
| 400    | `limit` is outside the `1`–`1000` range.                       |
| 401    | Missing or invalid Bearer token.                               |
| 403    | Authenticated, but the caller is not an `admin` or `root`.      |
| 500    | Database error. Contact the BTC Map team.                      |

### Add Place Image

Signed-in users can upload a photo for a place directly, without filing a
[report](place-reports.md). This is the endpoint for community-contributed place
photos (storefronts, interiors, signage). Uploads are stored against the place
with `type = "user"` and attributed to the caller in `created_by` and `author`.

#### Authentication

Requires a Bearer token obtained from the [Auth](auth.md) endpoint. Any
signed-in user may upload; no special role is required.

#### Request

```bash
curl --request POST \
     --url 'https://api.btcmap.org/v4/places/42/images' \
     --header "Authorization: Bearer $ACCESS_TOKEN" \
     --header 'Content-Type: application/json' \
     --data '{ "data_base64": "<base64-encoded image>" }'
```

#### Path Parameters

| Parameter | Type   | Example                   | Description                                                              |
|-----------|--------|---------------------------|--------------------------------------------------------------------------|
| `id`      | String | `42` or `node:1234567890` | **Required**. Place ID (numeric) or an OSM reference (`node:…`, `way:…`, `relation:…`). |

#### Request Body

| Field         | Type   | Required | Description                                                                                              |
|---------------|--------|----------|----------------------------------------------------------------------------------------------------------|
| `data_base64` | String | Yes      | Base64-encoded raster image. Subject to the same constraints as report evidence: PNG, JPEG or WebP only; at most 10 MB decoded; at most 20,000 px on either side. |

The image is fully decoded and validated before anything is stored, so an
invalid upload returns `400` without creating a row.

#### Response

Returns the stored image, in the same shape as an item from
[List Place Images](#list-place-images):

```json
{
  "id": 4,
  "place_id": 42,
  "type": "user",
  "width": 1024,
  "height": 768,
  "size_bytes": 184320,
  "created_at": "2026-10-01T04:22:53.706Z",
  "created_by": 17,
  "author": { "id": 17, "name": "satoshi" }
}
```

#### Errors

| Status | Meaning                                                                                                          |
|--------|------------------------------------------------------------------------------------------------------------------|
| 400    | Invalid request body, or the image is not valid base64 / too large / not a supported raster format.               |
| 401    | Missing or invalid Bearer token.                                                                                  |
| 404    | The place does not exist.                                                                                         |
| 500    | Database error. Contact the BTC Map team if this persists.                                                        |

### Get Place Image

Serves the stored bytes. Supports on-the-fly raster resizing, so clients can
request exactly the dimensions they need without downloading a multi-megabyte
master asset.

```bash
curl -o evidence.jpg 'https://api.btcmap.org/v4/places/42/images/3'
```

#### Path Parameters

| Parameter  | Type   | Example | Description                                                                              |
|------------|--------|---------|------------------------------------------------------------------------------------------|
| `id`       | String | `42`    | **Required**. Place ID (numeric) or an OSM reference. Must match the image's place.      |
| `image_id` | Number | `3`     | **Required**. Image ID from [List Place Images](#list-place-images).                     |

#### Query Parameters

| Parameter | Type    | Example | Default       | Description                                              |
|-----------|---------|---------|---------------|----------------------------------------------------------|
| `w`       | Integer | `256`   | source width  | Maximum output width in pixels.                          |
| `h`       | Integer | `256`   | source height | Maximum output height in pixels.                         |

`w` and `h` must each be greater than `0` when provided; a value of `0`
returns `400 invalid_input`. Resizing behaves exactly like
[Get Area Image](areas.md#get-area-image): bounds are maximums, the image is
never upscaled, and resizing is skipped (original bytes returned) when the
source already fits.

The response `Content-Type` is set from the stored bytes. Uploaded images are
restricted to PNG, JPEG and WebP at upload time, so these images are always
raster.

#### Errors

| Status | Meaning                                                                                       |
|--------|-----------------------------------------------------------------------------------------------|
| 400    | `id` too long, or `w`/`h` set to `0`.                                                          |
| 404    | The place does not exist, the image does not exist, or the image belongs to a different place. |

### Get Primary Place Image

Serves the bytes of the place's highest-priority image, using the same order as
[List Place Images](#list-place-images): an admin-ordered image comes first, in
`position` order, otherwise the newest image wins. Useful for showing a single
cover photo without fetching the list first. Returns `404` when the place has no
images.

```bash
curl -o primary.jpg 'https://api.btcmap.org/v4/places/42/images/primary?w=512&h=512'
```

#### Path Parameters

| Parameter | Type   | Example                   | Description                                                              |
|-----------|--------|---------------------------|--------------------------------------------------------------------------|
| `id`      | String | `42` or `node:1234567890` | **Required**. Place ID (numeric) or an OSM reference (`node:…`, `way:…`, `relation:…`). |

#### Query Parameters

| Parameter | Type    | Example | Default       | Description                                              |
|-----------|---------|---------|---------------|----------------------------------------------------------|
| `w`       | Integer | `256`   | source width  | Maximum output width in pixels.                          |
| `h`       | Integer | `256`   | source height | Maximum output height in pixels.                         |

Resizing works exactly like [Get Place Image](#get-place-image).

The response carries `Cache-Control: public, max-age=86400` (a one-day cache)
and an `ETag` derived from the chosen image and the `w`/`h` query parameters.
Send the `ETag` back in `If-None-Match` to revalidate: when it still matches,
the API returns `304 Not Modified` without a body. Because the primary image
can change after a new upload, delete or reorder, clients may see the previous
primary for up to one day.

#### Errors

| Status | Meaning                                                                                          |
|--------|--------------------------------------------------------------------------------------------------|
| 400    | `id` too long, or `w`/`h` set to `0`.                                                             |
| 404    | The place does not exist or has no images.                                                       |

### Delete Place Image

Deletes a place image the caller is allowed to remove. A regular user may only
delete images they uploaded themselves (`created_by` matches the authenticated
user); users with the `admin` or `root` role may delete any image. This is how a
user removes a photo that was uploaded by mistake.

#### Authentication

Requires a Bearer token obtained from the [Auth](auth.md) endpoint.

#### Request

```bash
curl --request DELETE \
  --url 'https://api.btcmap.org/v4/places/42/images/4' \
  --header "Authorization: Bearer $ACCESS_TOKEN"
```

#### Path Parameters

| Parameter  | Type   | Example                   | Description                                                                              |
|------------|--------|---------------------------|------------------------------------------------------------------------------------------|
| `id`       | String | `42` or `node:1234567890` | **Required**. Place ID (numeric) or an OSM reference. Must match the image's place.      |
| `image_id` | Number | `4`                       | **Required**. Image ID from [List My Place Images](#list-my-place-images) or [List Place Images](#list-place-images). |

#### Response

Returns the deleted image metadata, in the same shape as an item from
[List Place Images](#list-place-images):

```json
{
  "id": 4,
  "place_id": 42,
  "type": "user",
  "width": 1024,
  "height": 768,
  "size_bytes": 184320,
  "created_at": "2026-10-01T04:22:53.706Z",
  "created_by": 17,
  "author": { "id": 17, "name": "satoshi" }
}
```

The stored bytes are removed; subsequent requests for the image return `404`.

#### Errors

| Status | Meaning                                                                                       |
|--------|-----------------------------------------------------------------------------------------------|
| 400    | `id` too long.                                                                                |
| 401    | Missing or invalid Bearer token.                                                              |
| 403    | The image belongs to another user and the caller is not `admin` or `root`.                     |
| 404    | The place does not exist, the image does not exist, or the image belongs to a different place. |
| 500    | Database error. Contact the BTC Map team.                                                     |

### Reorder Place Images

Sets the display order of a place's `user` images, so the storefront can come
first, then the interior, then the rest. Restricted to `admin` and `root` users.
`report` images are never ordered.

The body lists **every** `user` image of the place exactly once, in the new
order. The images get `position` `0`, `1`, `2`, … in one transaction. A list
that leaves an image out or names one that isn't a `user` image of this place
(e.g. a photo was uploaded or deleted after the caller loaded the list) is
rejected with `409` and nothing changes; reload the list and try again.

Images uploaded later have no `position`, so they are listed after the ordered
ones until the next reorder.

#### Authentication

Requires a Bearer token belonging to a user with the `admin` or `root` role.

#### Request

```bash
curl --request PUT \
  --url 'https://api.btcmap.org/v4/places/42/images/order' \
  --header "Authorization: Bearer $ACCESS_TOKEN" \
  --header 'Content-Type: application/json' \
  --data '{ "image_ids": [5, 3, 4] }'
```

#### Path Parameters

| Parameter | Type   | Example                   | Description                                                              |
|-----------|--------|---------------------------|--------------------------------------------------------------------------|
| `id`      | String | `42` or `node:1234567890` | **Required**. Place ID (numeric) or an OSM reference (`node:…`, `way:…`, `relation:…`). |

#### Request Body

| Field       | Type     | Required | Description                                                                 |
|-------------|----------|----------|-----------------------------------------------------------------------------|
| `image_ids` | Number[] | Yes      | Every `user` image ID of the place, in display order. 1 to 500 IDs, no duplicates. |

#### Response

The place's `user` images in their new order, in the same shape as
[List Place Images](#list-place-images):

```json
[
  { "id": 5, "place_id": 42, "type": "user", "width": 1024, "height": 768, "size_bytes": 184320, "created_at": "2026-10-03T09:10:00.000Z", "created_by": 17, "author": { "id": 17, "name": "satoshi" }, "position": 0 },
  { "id": 3, "place_id": 42, "type": "user", "width": 1024, "height": 768, "size_bytes": 184320, "created_at": "2026-10-01T04:22:53.706Z", "created_by": 17, "author": { "id": 17, "name": "satoshi" }, "position": 1 },
  { "id": 4, "place_id": 42, "type": "user", "width": 768, "height": 1024, "size_bytes": 163840, "created_at": "2026-10-02T12:00:00.000Z", "position": 2 }
]
```

#### Errors

| Status | Meaning                                                                                          |
|--------|--------------------------------------------------------------------------------------------------|
| 400    | `id` too long, `image_ids` empty or longer than 500, or `image_ids` has duplicates.               |
| 401    | Missing or invalid Bearer token.                                                                 |
| 403    | Authenticated, but the caller is not an `admin` or `root`.                                        |
| 404    | The place does not exist.                                                                        |
| 409    | `image_ids` doesn't match the place's current `user` images. Reload the list and try again.       |
| 500    | Database error. Contact the BTC Map team.                                                        |
