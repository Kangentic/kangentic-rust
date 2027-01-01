# Importing from other boards

[`adapters`](adapters/README.md) has a crate for each service, `shared` what they have in common (sign-ins, encrypted files, requests), and `registry` the list of them all.

What a service needs before it can be used, and how its sign-in works, is in [Boards](../../../docs/integrations/boards.md).
