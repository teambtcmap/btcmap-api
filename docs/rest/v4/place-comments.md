# Place Comments REST API (v4)

Comments add valuable context to BTC Map places. They are also spam-free thanks to Great Satswall. Publishing is anonymous by default, but callers can opt into a public comment, and authenticated requests can reduce payment friction.

## Available Endpoints

- [Get a Comment Quote](#get-a-comment-quote)
- [Order Comment](#order-comment)
- [Sync Comments](#sync-comments)
- [Get a Comment](#get-a-comment)
- [Search Comments](#search-comments)
- [List My Comments](#list-my-comments)
- [Update Comment Anonymity](#update-comment-anonymity)
- [Restore Comment](#restore-comment)
- [Delete Comment](#delete-comment)

### Get a Comment Quote

Comments are a paid feature. Always get the latest quote and show it to the user before they commit to the purchase.

#### Example Request

```bash
curl https://api.btcmap.org/v4/place-comments/quote
```

#### Example Output

```json
{
  "quote_sat": 500,
  "admin_quote_sat": 1
}
```

`quote_sat` is the price that applies to the caller: requests carrying an
`admin` or `root` token receive the admin price, everyone else the regular
comment price. `admin_quote_sat` is always the discounted admin/root price.
The same applicable price is used for the invoice created when ordering a
comment.

### Order Comment

Once the user has seen the quote and typed their comment, you can use this endpoint to submit the comment intent and fetch the actual Lightning invoice.

#### Example Request

```bash
curl --request POST \
     --url 'https://api.btcmap.org/v4/place-comments' \
     --header 'Content-Type: application/json' \
     --data '{"place_id": "12345", "comment": "Amazing view!"}'
```

#### Request Parameters

| Parameter | Type    | Example                      | Comments                                                                                   |
|-----------|---------|------------------------------|--------------------------------------------------------------------------------------------|
| place_id  | string  | 12345                        | -                                                                                          |
| comment   | string  | Bitcoiner owned, I recommend | Sensible length limits apply, don't submit War and Peace                                   |
| anonymous | boolean | true                         | Optional, defaults to `true`. Set to `false` to publish publicly. Authorized requests record the author's user id either way. |

#### Example Response

```json
{
  "invoice_id": "dd79bb72-6535-4ada-a683-88b6e8550f14",
  "invoice": "lnbc..."
}
```

### Sync Comments

Incrementally fetch comments changed since a timestamp.

#### Example Request

```bash
curl 'https://api.btcmap.org/v4/place-comments?updated_since=2025-01-01T00:00:00Z'
```

#### Parameters

| Parameter | Type | Default | Description |
|-----------|------|---------|-------------|
| `updated_since` | ISO 8601 datetime | `1970-01-01T00:00:00Z` | Return comments updated after this time. |
| `limit` | Integer | unlimited | Maximum number of comments to return. |
| `include_deleted` | Boolean | `false` | Whether to include deleted comments. |

Each comment includes `anonymous` and, for public comments posted by an
authenticated user, `user_id`. `user_id` is omitted for anonymous comments.
Comments awaiting payment confirmation are hidden from every public endpoint,
even when `include_deleted=true` is passed.

### Get a Comment

```bash
curl https://api.btcmap.org/v4/place-comments/{id}
```

Returns a single comment with the same fields as the sync response.

### Search Comments

Moderation search available to `admin`, `root` and `area_manager` users.
Moderators with a non-empty geofence only see comments on places inside their
fenced areas; requesting an area outside the geofence returns `403`.

```bash
curl 'https://api.btcmap.org/v4/place-comments/search?area_ids=12,34&include_deleted=true&limit=50&offset=0' \
  -H 'Authorization: Bearer <token>'
```

| Parameter | Type | Default | Description |
|-----------|------|---------|-------------|
| `include_deleted` | Boolean | `false` | Include soft-deleted comments. |
| `area_ids` | String | - | Comma-separated area IDs to filter by. |
| `limit` | Integer | `100` | Page size, clamped to `1`–`500`. |
| `offset` | Integer | `0` | Number of matching comments to skip. |

Returns an array of comment items, newest updated first.

### List My Comments

Returns every comment posted by the authenticated user, including anonymous
ones. Requires a Bearer token.

```bash
curl 'https://api.btcmap.org/v4/users/me/comments' \
  -H 'Authorization: Bearer <token>'
```

Supports the same `updated_since`, `limit` and `include_deleted` query
parameters as [Sync Comments](#sync-comments). Deleted comments are excluded by
default and carry `deleted_at` when `include_deleted=true` is passed.

### Update Comment Anonymity

Lets the author of a comment switch between anonymous and public. Requires a
Bearer token for the comment's author. The change bumps `updated_at`, so
incremental sync clients receive the updated record, including `user_id` when
the comment becomes public.

Moderators may also un-delete a soft-deleted comment by sending
`{"deleted_at": null}` (see [Restore Comment](#restore-comment)).

```bash
curl --request PATCH \
     --url 'https://api.btcmap.org/v4/place-comments/123' \
     --header 'Authorization: Bearer <token>' \
     --header 'Content-Type: application/json' \
     --data '{"anonymous": false}'
```

### Restore Comment

Un-deletes a soft-deleted comment. The author may restore their own comment;
`admin`, `root` and `area_manager` users may also restore comments by others
within their geofence. Restoring bumps `updated_at` and refreshes the place's
comment count. Comments still awaiting payment confirmation cannot be restored
through this endpoint; they are published only when their invoice is paid.

```bash
curl --request POST \
     --url 'https://api.btcmap.org/v4/place-comments/123/restore' \
     --header 'Authorization: Bearer <token>'
```

### Delete Comment

Soft-deletes a comment. Regular users may delete their own comments; `admin`,
`root` and `area_manager` users may also delete comments authored by others,
provided the place falls inside their geofence when one is set. The row is
retained with `deleted_at` set and `updated_at` bumped so sync clients can
evict it.

```bash
curl --request DELETE \
     --url 'https://api.btcmap.org/v4/place-comments/123' \
     --header 'Authorization: Bearer <token>'
```

Returns the deleted comment item with `deleted_at` set.

| Status | Meaning |
|--------|---------|
| 401 | Missing or invalid Bearer token. |
| 403 | Moderator is outside their geofence. |
| 404 | The comment does not exist, is already deleted, or belongs to another user and the caller is not a moderator. |