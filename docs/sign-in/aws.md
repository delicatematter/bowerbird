# AWS load balancer

An Application Load Balancer signs people in, and Bowerbird takes that sign-in as its own.

1. On the listener, add an authenticate action, OIDC or Cognito, before the one that forwards to Bowerbird. Ask for the scopes `openid email`.
2. Copy the load balancer's ARN.
3. In Bowerbird, open Settings > Sign-in and tokens. Under Sign-in provider choose AWS.
4. Paste the ARN into `auth.aws.load_balancer`.
5. Fill in `auth.allowed_emails` or `auth.allowed_domains`, and save. Bowerbird restarts.

Passwords still work until you turn Password sign-in off. To do that, sign out, open Bowerbird through the load balancer again and turn it off there.

Sign out works only while the load balancer keeps its built-in cookie name, `AWSELBAuthSessionCookie`.
