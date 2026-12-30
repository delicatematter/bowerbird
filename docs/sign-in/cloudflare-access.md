# Cloudflare Access

Cloudflare Access signs people in, and Bowerbird takes that sign-in as its own.

1. Add Bowerbird as a self-hosted application in Cloudflare Access.
2. Copy the application's AUD tag.
3. In Bowerbird, open Settings > Sign-in and tokens. Under Sign-in provider choose Cloudflare Access.
4. In `auth.cloudflare_access.team`, type the part of your team domain before `.cloudflareaccess.com`.
5. Paste the tag into `auth.cloudflare_access.audience`.
6. Fill in `auth.allowed_emails` or `auth.allowed_domains`, and save. Bowerbird restarts.

Passwords still work until you turn Password sign-in off. To do that, sign out, open Bowerbird through Cloudflare Access again and turn it off there.
