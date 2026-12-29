# Acceptable use: cheats and hacked clients

Horizon is built so people can make clients, patches and mods with it. It is not a base for cheat clients. This
page says what the project will and will not do about them. It is a project policy, not a licence term: see
[What this can and cannot do](#what-this-can-and-cannot-do).

## What the project does not accept

The Horizon repositories, releases, mod catalogue and community channels will not carry, link to or promote:

- **Cheats and hacked clients**: anything whose purpose is to give a player an advantage the server's rules do not allow, or
  to get around a server's protection. Examples: killaura or aim assistance, reach or hitbox extension, velocity or knockback
  changes, x-ray, fly or speed hacks, auto-clickers and macros that play the game for you, packet manipulation to bypass
  checks, anything that hides a client from a server's anticheat, and "ghost" or "legit cheating" modes.
- **Exploit tooling**: code to crash, grief or dupe on other people's servers.
- **Account and credential theft**: token loggers, session stealers, fake login screens, anything that sends a player's
  Minecraft account details anywhere but Mojang's and Microsoft's own login.
- **Malware** of any kind, hidden in a mod, a build step, a release asset or a dependency.
- **Tools to evade bans**, to spoof another player, or to impersonate the project.

A pull request that adds any of these is closed and the author may lose the right to contribute. A mod that does it is not
listed in the catalogue and is removed from it if it was.

## The judgement calls

Many harmless client features are banned on some servers (a free camera, a zoom, key-press tricks, hitbox outlines). The
project's line is **what the feature does to other players**, not what a server happens to ban:

- Information the game already gives you, shown better (a coordinates box, a durability bar): accepted.
- Convenience for you alone that changes nothing a server can see: accepted.
- Anything that changes what a server sees or computes about you in a fight, or shows what the game hides: not accepted.

When a mod is accepted but a server may still ban it, the mod's page says to check the server's rules. A server's own rules always
win: the player is responsible for following them.

## Servers and anticheat

Horizon's dedicated server has its own anticheat ([anticheat.md](anticheat.md)). Server owners decide what is allowed on their
servers; Horizon does not hide itself from them. Nothing in the project makes a client look like another client.

## How to report

- **A cheat or hacked client built on Horizon:** open an issue titled **Abuse report** on this repository, or message the owner
  [`pxdns`](https://github.com/pxdns) on GitHub. Include a link and what it does. Reports about code in this repository are
  acted on first; for a fork elsewhere the project can report it to the host (GitHub's policy covers malware and, where it
  copies this project's trademarks, impersonation) and to the people whose names it uses.
- **A security flaw in Horizon itself:** see [security.md](security.md). Do not post it publicly.

## What the project does about a report

1. Looks at it within a few days.
2. Removes what is in its own repositories, releases and catalogue, and says so in the issue.
3. Reports clear malware, credential theft and impersonation to the host.
4. Ends the contribution rights of whoever added it on purpose.

## What this can and cannot do

What a project can enforce depends on the licence its code is under, and that is a decision for the maintainers and a lawyer,
not for this page.

- **Today the repository's [LICENSE](../LICENSE) is MIT.** MIT lets anyone who has the code copy, change and share it, forever,
  and it cannot be taken back or limited to certain uses. Under MIT the project cannot stop a fork from becoming a cheat client;
  it can only decide what *it* hosts, protect *its name*, run servers that tell cheats apart and report abuse to hosts.
- **If the project instead gives out the source on application, with a review of every client, it needs a licence that says so**
  (who may use it, what a client may not do, that access ends if the terms are broken, and that clients are reviewed and listed).
  See [source-access.md](source-access.md). Code that is already MIT, including Horizon's own, stays MIT for the copies already
  given out; the new terms apply to what is released under them.

In both cases the project can:

- decide what **it** hosts, accepts and lists (this page);
- protect **its name** ([trademarks.md](trademarks.md));
- run **servers and tools** that tell cheats apart ([anticheat.md](anticheat.md));
- answer **takedown notices** and ask hosts to act on abuse ([dmca.md](dmca.md)).

This page is guidance for people who use and contribute to the project. It is not legal advice.
