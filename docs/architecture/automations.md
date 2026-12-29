# Automations

An Automation is one or more triggers, and a form or a Script that says what to do at each. Read this before you add a trigger or an action, or change what fires one. Without it, the likely mistakes are a run nobody asked for, a memory of what an action did, and a step that waits for a Script.

- `bowerbird-script` runs Rhai with limits. Adapters use it too ([plugins.md](plugins.md#scripts)).
- `bowerbird-automations` holds the Config item, the form's code, what a Script reads and answers, and the test events. It knows no store.
- `bowerbird-wants/src/automation.rs` fires a trigger inside a transaction and notes each run.
- `bowerbird-engine/src/automated.rs` fires the ones a Job reaches.
- `bowerbird/src/webhooks.rs` sends the webhooks they ask for.

| Trigger | Fires |
|---|---|
| `title.requested` | once a new Want is written, not in an Import |
| `title.identified` | when a person or an agent picked the match, by `title_update` or by the ids of `title_create` (`WantRecord::picked_by`), whichever match comes first |
| `title.metadata_refreshed` | at a Title's first details, by any way, and at each later look-up |
| `title.matched` | once a choice is written, before the client gets the Release |
| `title.download_started` | once the client took it |
| `title.download_stalled` | when the stored progress first has a stall, with or without a byte |
| `title.placed` | once a Release's files are in the Library, with the Event of that name |

Each can change Tags and send a webhook. None fires before its step is written. An Automation that tags by what a Title is runs at `title.identified` and `title.metadata_refreshed`.

### An Automation has several triggers
**Chose:** `triggers` is a set, and the Automation runs at each. A form tests what every one of them knows (`Trigger::knows`), and a test runs the events of each.
**Over:** one trigger that stands for several steps, as "changed" would; a copy of the Automation for each step.
**Because:** a person sees each step it runs at, and picks them. A first match a person picks fires two of them, and an Automation on both runs twice.

### A List fires nothing for a Title already here
**Chose:** a run that finds a Title on a List notes the List on it. An Automation with a condition on that List holds at the Title's next trigger.
**Over:** a run for each Title a List is found to hold.
**Because:** nothing happened to the Title, and a first reading of a long List would run every Automation for each Title on it.

### A test event carries what the trigger knows, and no more
**Chose:** `AutomationEvent::new` keeps of a Title what is known at the trigger. At `title.requested` that is its name, kind, year, Lists and the Tags picked for it. `Trigger::knows` lets a form test only those.
**Over:** a lookup as it is added; whatever facts happen to be there.
**Because:** a condition on a genre passed its test and never matched a real add.

### An add is judged by the Tags its match will give
**Chose:** an add fires `title.requested`, and then foresees the Tags of `title.metadata_refreshed` (`automation::foreseen`), of which nothing is kept. An add no Media path takes is rolled back.
**Over:** judging it by the Tags it has as it is added.
**Because:** a Tag from a genre comes only at the match, and it can pick the Media path.

## What a Script may do

### A Script answers what to do, and Bowerbird does it
**Chose:** `run(event)` returns a list of actions, made by `tag_add`, `tag_remove` or `webhook_send`. A trigger refuses an action it cannot take.
**Over:** host functions that act at once.
**Because:** a test then runs the same Script on made-up events and has nothing to undo.
**Revisit if:** an action needs the answer of an earlier one.

### No trigger holds a step
**Chose:** a Script answers inside the transaction that writes the step. Each has 2 seconds of its own, so a slow one makes no other be skipped.
**Over:** a step that waits until an Automation lets it go on.
**Because:** a waiting step needs its own state, page and way out. The store has one writer, so a slow Script would hold up every other write.
**Revisit if:** an Automation has to ask a person or another service.

### An Automation starts, picks and cancels nothing
**Chose:** it changes Tags and sends webhooks. No action reaches a Want, a Release or a Download.
**Over:** actions that search, choose or cancel.
**Because:** Profiles and Rules choose. A second chooser would make a choice nobody can explain, and so would a cancel in the middle of one.

### A Script that fails stops nothing
**Chose:** the step goes on, and a Warning names the line.
**Over:** stopping at a failure.
**Because:** a typing mistake would otherwise stop every add.

## Webhooks

What a receiver gets and checks is in [webhooks.md](../webhooks.md).

### A webhook is written with its step and sent by a Task
**Chose:** the table `webhook` takes what it says in the step's transaction. Once a second `Engine::send_webhooks_at` queues a `webhook.send` Task for each row that has none and runs up to 8 that are due. The row goes once it is sent. One that failed waits as a look-up that failed does: 5 minutes more each time, up to an hour ([tasks.md](tasks.md#a-background-task-is-a-run-apart-that-no-page-shows)).
**Over:** sending inside the step; a queue of its own; one try.
**Because:** a step that is rolled back then told nobody, and a slow receiver holds up nothing. Tasks already wait, try again and outlive a restart. The step is stored in `bowerbird-wants`, which knows no Tasks, so the row stands between them.
**Given up:** the order they arrive in. A crash between the answer and the delete sends one twice, with the same `id`.
**Revisit if:** a receiver that is gone for good keeps too many waiting.

### A receiver that fails changes nothing
**Chose:** the failure is its own Warning, `webhook_failed`, and the Automation's last run reads it from there while it is open. A later webhook that is sent closes it, and so does a save, which `warning.closed` then names with the webhooks it dropped.
**Over:** a list of deliveries; sharing `automation_failed`, which a webhook that is sent must not close.
**Because:** a person looks in one place for why an Automation did not work.

### The URL is a field, not an argument
**Chose:** `webhook.url` and `webhook.headers` are fields of the item. `webhook_send()` sends there, once for an event. Two receivers are two Automations.
**Over:** `webhook_send(url, headers)`.
**Because:** a header's value is a Secret, which goes only to the address it was given for ([secrets.md](secrets.md#a-moved-address-needs-its-secret-again)). Code can compute an address, and an agent can write code.

### Every header a person fills in is a Secret
**Chose:** each value is stored encrypted, and Export writes only the names. Code may add headers of its own, but none that holds a credential by definition, such as `authorization`. A person's wins over the code's, and Bowerbird's own are set last.
**Over:** a choice of secret or plain for each header.
**Because:** nobody has to judge which value is one.

### The signature is a detached JWS that names its time and address
**Chose:** compact JWS with ES256, its payload left out, in `X-BB-Sig`. The protected header has `kid`, `iat` and `url`.
**Over:** an HMAC with a shared secret; a signature format of our own; an unencoded payload (RFC 7797), which few libraries read.
**Because:** any JOSE library checks it, and a receiver holds no secret. `iat` and `url` are signed, so a request cannot be sent again later or to another receiver.

### One key for the install, and Rotate replaces it at once
**Chose:** the Secret `webhook.signing_key`, made at a start that finds none. `webhook_key_rotate` writes a new one, and no old one is kept.
**Over:** a key for each Automation; two keys for a while.
**Because:** people rotate a key that leaked, and it must not sign then.
**Revisit if:** a receiver cannot take a new key without a gap.

### A webhook may go home and not to a link-local address
**Chose:** `url_field::refused_at` refuses link-local, unspecified, multicast and broadcast addresses. A name is checked as it is resolved for the connection. No redirect is followed.
**Over:** the public internet alone; any address.
**Because:** most receivers are at home, and a cloud machine gives out its own credentials at a link-local address.

## What a run leaves

### An Automation runs only when its trigger fires
**Chose:** a save, a switch, a move and a delete run nothing, and no button runs one.
**Over:** a run over every Title at a save; Run now on the list.
**Because:** a person then knows when one runs, and most triggers have no meaning without their step.
**Revisit if:** people want an Automation applied to the Titles they already have.

### An action has no memory and no undo
**Chose:** a Tag's origin says `automation` and not which. A Tag stays when the Automation that added it is changed, turned off or deleted, or no longer holds, and at a rematch. Only a person's `added` and `removed` outlast a run.
**Over:** keeping what each one gave and taking it back when it no longer gives it.
**Because:** a webhook cannot be taken back either, so one rule holds for every action. `tag_remove` says what a person wants gone.

### A Tag an Automation changes fires nothing
**Chose:** `Step::run` goes through the Automations of a step once, and each sees the Tags the one before it left. The result is written with no further run.
**Over:** running again until the Tags stay the same.
**Because:** two Automations that undo each other would never end.

### What Bowerbird tags by itself are ordinary Automations
**Chose:** `SHIPPED` holds ten, which a start places once, as it does the shipped Adapters. They are a person's own from then on.
**Over:** rules in code; items each version writes again.
**Because:** a person can read, change and delete each one, and no page has to tell two kinds apart.
**Given up:** an install that has them takes no later change to them.

## The form

### The form's Script is made from it each time
**Chose:** a form stores only itself, and `generate` makes its code. Edited code is stored with the form it came from, so Reset can bring that back.
**Over:** storing both always; reading a form out of code.
**Because:** two copies can differ. Code that a person changed has no form in general.

### A description belongs to the Automation
**Chose:** `description` is a field of its own, at one place in the form and above the code. Only edited code turns Switch to form off.
**Over:** reading the code's first comment; a description for code alone.
**Because:** nothing a person wrote is lost or hidden.

### A save runs every test event
**Chose:** an item is refused when its code does not compile, or fails on one of the test events. An agent's save goes through the same check.
**Over:** a compile alone.
**Because:** Rhai finds a wrong name only when the line runs.
