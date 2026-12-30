# Pomerium

Pomerium signs people in, and Bowerbird takes that sign-in as its own.

1. Give Pomerium a signing key, and set `pass_identity_headers: true` on the route to Bowerbird.
2. In Bowerbird, open Settings > Sign-in and tokens. Under Sign-in provider choose Pomerium.
3. In `auth.pomerium.url`, type the address people open Bowerbird at, like `https://bowerbird.example.com`. Bowerbird reads the signing keys there, so it must reach that address too.
4. Fill in `auth.allowed_emails` or `auth.allowed_domains`, and save. Bowerbird restarts.

Passwords still work until you turn Password sign-in off. To do that, sign out, open Bowerbird through Pomerium again and turn it off there.
