# Source access by application (draft)

**Draft for the maintainers and a lawyer. It is not in force until the project's licence says so.** It writes down the plan
announced to the community: the Web Horizon source is released to people who apply, and every client built on it is reviewed.

## The plan

- **Anyone may apply** for access to the source, to make clients, patches, mods or other projects. A short proposal says what
  it is and shows the applicant can build it.
- **Every Horizon-based client is reviewed** before it is listed: no cheats, no malicious code, no practices that harm the
  community (see below). Approved clients are listed on the official website; people may host their own client site too.
- **Access can be withdrawn.** A client that breaks the rules loses access to updates, and if it does something harmful the
  project asks its host (GitHub, a site's host) to take it down ([dmca.md](dmca.md), [acceptable-use.md](acceptable-use.md)).

## What a client may not do

- carry cheats, hacked-client features or anything that bypasses a server's protection ([acceptable-use.md](acceptable-use.md));
- carry malware, steal accounts or send a player's data anywhere undisclosed;
- fill the game with advertising or spam;
- lock the server list or block competing servers;
- present itself as the official client or use the project's names and logos ([trademarks.md](trademarks.md));
- redistribute the source to people who have not been approved, or ship Minecraft's files ([legal-web.md](legal-web.md)).

## What has to be true for any of this to hold

1. **A licence that says it.** A repository under MIT cannot do this: MIT allows everyone with a copy to share it and use it
   for anything, and it cannot be revoked. The access terms need to be the licence of the released source: who may use it,
   the conditions above as conditions of that use, how and when access ends, and that clients are reviewed. A lawyer should
   write it. Horizon's original code is MIT already and stays MIT where it was given out under MIT; the terms cover what is released under them.
2. **The right to license.** Each contributor's work needs to be released under the new terms with their agreement
   (a contributor agreement, or each contributor's written yes). Copyright is held by whoever wrote the code, and a takedown
   notice can only come from a rights holder.
3. **Honest identification of copies.** Identifying who a leaked copy came from is useful and reasonable if it is **done in the
   source the recipient is given and is stated in the terms they accept**: for example a unique, disclosed marker in each approved
   copy, kept with the application record. It should not be code that quietly sends a machine ID home when someone compiles:
   that is tracking people's computers, it needs consent and a privacy notice in many countries, and it is the behaviour the
   review exists to keep out of clients.
4. **Takedowns need a rights holder and a breach.** A notice is only valid if the sender owns the copyright (or acts for the
   owner) and the material infringes it; knowingly sending a false one carries liability ([dmca.md](dmca.md)).

## Open questions for the maintainers

- Which licence, and who drafts it?
- Who reviews applications and clients, against which written checklist, and how long does it take?
- How are contributors' rights collected?
- What happens to approved clients if the project stops reviewing?

This page is a plan, not legal advice.
