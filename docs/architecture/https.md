# HTTPS

How Bowerbird serves HTTPS itself, for an install with no proxy in front. Read it before you change the listener.

`server.custom_certificate.enabled` turns it on. It needs an `https://` `server.public_url`, a certificate file and a key file. Bowerbird gets no certificate of its own: another tool does, and writes the two files.

### The certificate is two files, read again every minute
**Chose:** `server.custom_certificate` names a certificate file and a key file. `CustomCertificate::run` reads them every minute and after a save, and a good pair replaces the one in use. A bad pair replaces nothing.
**Over:** pasting both into the page, kept as secrets; watching the folder; a schedule.
**Because:** certificates are renewed every few weeks by a tool that writes files. A pasted pair would run out unless a person pasted again. A folder watch misses changes on network mounts and through links. A schedule would keep a run each minute that says nothing.
**The exception:** a secret is otherwise never plain text on disk (INVARIANTS.md 9). This key is another tool's file, in plain text before Bowerbird reads it, so a sealed copy would protect nothing. Bowerbird never stores, shows or logs it.

### A save checks the files first
**Chose:** `custom_certificate::joint_check` reads both files at a save that turns HTTPS on, or changes a path or the address. The refusal stands at the field. A token's save is refused before the files are looked at.
**Over:** saving, then showing a failed state.
**Because:** the person is still at the page. An answer about the files would tell a token which files exist.

### The files are picked, never typed
**Chose:** the page picks both with Browse, over `folder_list` with `files`. It names every file and opens none. One Bowerbird may not read is refused at its field by the save, so a key written by the wrong user is seen, not missing.
**Over:** a text field; a second browser for files.
**Because:** a mistyped path is then not possible, and there is one way to look through the server's folders.

### A certificate that has run out is still served
**Chose:** the last good pair stays in use past its end, and the page and a warning say so.
**Over:** going back to plain HTTP.
**Because:** a browser warns about the date and lets a person through. Plain HTTP would send passwords in the clear.

### One port tells TLS from plain HTTP
**Chose:** the listener reads each connection's first byte. A TLS hello is served TLS, and anything else is plain HTTP.
**Over:** a second port.
**Because:** the container publishes one port, and turning HTTPS on needs no other.

### Plain HTTP is only redirected, once there is a certificate
**Chose:** while a certificate is served, every plain HTTP request gets a 307 to the same path at `server.public_url`. Until then plain HTTP is served.
**Over:** serving both; a 308; the redirect from the moment the switch is on.
**Because:** a password or token sent over plain HTTP can be read on the way. Browsers keep a 308, which would shut people out after the switch goes off. With no usable certificate HTTPS answers nobody, so a redirect would hide why.
