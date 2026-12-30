# Google IAP

Google IAP signs people in, and Bowerbird takes that sign-in as its own.

1. Put Bowerbird behind a load balancer with IAP on.
2. In Google Cloud, open IAP and the menu of your app. Copy the code under Get JWT audience code. It starts with `/projects/`.
3. In Bowerbird, open Settings > Sign-in and tokens. Under Sign-in provider choose Google IAP.
4. Paste the code into `auth.google_iap.audience`.
5. Fill in `auth.allowed_emails` or `auth.allowed_domains`, and save. Bowerbird restarts.

Passwords still work until you turn Password sign-in off. To do that, sign out, open Bowerbird through Google IAP again and turn it off there.
