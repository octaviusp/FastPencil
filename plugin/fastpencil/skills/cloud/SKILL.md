---
name: cloud
description: "Put FastPencil designs online on a server of your own: push, pull, sync, live, share a link, settle conflicts, keys, and running the server. Use when the user types /fastpencil:cloud, or asks to publish, share, sync or work with others on a .fig, or when a push stops on a conflict."
---

# FastPencil online

**Optional.** FastPencil needs no server and no account. Whoever wants teammates, a link or a copy elsewhere runs one: one program, one folder. Work offline at full speed and send it all at once. It leaves this Mac, so push only when the person asks for it.

## Is there a server?

`fastpencil online` answers with the designs there, or `no server yet`.

| They have | Do |
| --- | --- |
| An address and a key | Ask **them** to run `fastpencil login <address>`: it asks for the key. Never ask for a key in the chat, nor put one in a command |
| An address of an open server, as behind a VPN | Ask which name others should see, then `fastpencil setup "<name>" <address>` |
| Nothing, and they want one | [Run a server](#run-a-server) |

## Send and bring

```bash
fastpencil push                          # all that changed here since the last push, in every design; prints the addresses
fastpencil -w shop push                  # a workspace or design that was never online
fastpencil sync                          # the workspaces of the others, in ~/FastPencil and in `fastpencil ws`
fastpencil -w shop -f shop live          # each edit goes up by itself from here on; live off ends it
fastpencil -w shop -f shop share         # a link to look with no key: whoever has it can
fastpencil pull "shop/shop" shop.fig     # a design that is there, into a file here
fastpencil online                        # what is there, and which files here differ
```

`push` brings what others changed together with yours, layer by layer. Read the design again after one that says `with what others changed`.

## Conflicts

When somebody changed the same thing, `push` stops, lists each layer with `mine` and `theirs`, and has changed nothing. Settle it as a careful colleague:

1. Look at both: what was each after? The later idea is not always the better one, and what the person asked you for in this session is yours to keep.
2. If both can live, edit the layer here to a value that serves both. Else pick a side for each layer.
3. Push with every decision: `fastpencil -f shop.fig push --mine 1:606,1:610 --theirs 1:612`. `all` stands for every other one.
4. Tell the person what you kept and what you let go. Ask first when it undoes work of somebody else that they may not know of, as a new text or a whole section.

With `does not know this key`, ask the person to `login` again themselves.

## Run a server

From the folder FastPencil was installed from, on a machine with Docker:

```bash
export FASTPENCIL_URL=https://design.example.com FASTPENCIL_ADMIN_KEY=$(openssl rand -hex 32)
docker compose up -d
```

- The person runs it and keeps the key: they log in with it. Do not print it.
- It speaks plain HTTP on 8080: put a proxy with a certificate in front. To this Mac alone, `http://localhost:8080` will do.
- `fastpencil keys new ana` makes a key for each person or agent: view, edit or admin. `fastpencil keys` lists them, `fastpencil keys rm <id>` ends one.
- `FASTPENCIL_OPEN=1` takes no keys: whoever reaches the address sees and edits everything. Only behind a network that is itself the lock.
- Backup: `docker compose exec fastpencil fastpencil-server backup /data/backup`, then take that copy elsewhere.
