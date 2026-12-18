# signup

## Description

Creating new BTC Map accounts via RPC is no longer supported. Migrate to the REST v4 API:

1. Create the account with [`POST /v4/users`](../../rest/v4/users.md#create-user).
2. Obtain an API token with [`POST /v4/users/{username}/tokens`](../../rest/v4/users.md#create-token).

Calling the `signup` RPC method now returns JSON-RPC error code `-32601` (method not found) with a message pointing to the REST v4 endpoints.
