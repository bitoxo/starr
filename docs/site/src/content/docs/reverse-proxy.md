---
title: Reverse proxy and HTTPS
description: Complete setups for nginx, Caddy and Traefik, what Starr trusts, large uploads, and a LAN address beside the public one.
---

Starr speaks plain HTTP. Before anyone opens it over the internet, put a reverse proxy in front that does HTTPS. The examples use `starr.example.com`; replace it with your own name, which must already point to your proxy.

Starr needs a name of its own. It can't run under a path such as `example.com/starr`.

## Tell Starr about the proxy

Two variables and one changed port in the [Compose file](/quick-start/#2-save-the-compose-file):

```yaml
    environment:
      - STARR_PUBLIC_URL=https://starr.example.com
      - STARR_BEHIND_PROXY=true
    ports:
      - "127.0.0.1:7979:7979"
```

- `STARR_PUBLIC_URL` is the address in the browser, with `https://`. Starr refuses every sign-in and every change that comes from another one, and uses it for the links it sends.
- `STARR_BEHIND_PROXY=true` lets Starr believe what the proxy says about visitors.
- `127.0.0.1:` in front of the port means that only this machine reaches Starr directly. That fits a proxy that runs on the same machine, outside Docker.

If the **proxy runs in Docker** itself, it can't reach `127.0.0.1` of the machine. Put both containers in one Docker network, remove `ports:` from Starr altogether, and send the proxy to `http://starr:7979`. The Traefik example below does that.

Run `docker compose up -d` afterwards.

:::caution
Don't leave port 7979 open to everyone and count on a firewall such as ufw: ports that Docker publishes go past it.
:::

## nginx

nginx on the same machine as Starr, with a certificate you already have, for example from certbot. Save it where your nginx reads its sites, often `/etc/nginx/conf.d/starr.conf`:

```nginx
server {
    listen 80;
    server_name starr.example.com;
    return 301 https://$host$request_uri;
}

server {
    listen 443 ssl;
    server_name starr.example.com;

    ssl_certificate     /etc/letsencrypt/live/starr.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/starr.example.com/privkey.pem;

    proxy_http_version 1.1;
    proxy_set_header Host              $host;
    proxy_set_header X-Forwarded-For   $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;

    location / {
        proxy_pass http://127.0.0.1:7979;
    }

    # Members can upload their listening history as one large file.
    location = /api/v1/me/plays/import {
        proxy_pass http://127.0.0.1:7979;
        client_max_body_size 1g;
        proxy_request_buffering off;
        proxy_read_timeout 5m;
    }
}
```

Check and load it:

```sh
sudo nginx -t && sudo nginx -s reload
```

If you put Starr into a configuration you already have, keep `proxy_http_version 1.1`: without it, a download of a member's history that broke off can look complete.

If you add a `proxy_set_header` line inside a `location`, repeat the three others there: nginx then ignores those from the `server` block.

## Caddy

Caddy on the same machine as Starr. This is the whole `Caddyfile`; Caddy gets the certificate by itself:

```text
starr.example.com {
    reverse_proxy 127.0.0.1:7979
}
```

It sends the right headers without being told, and has no limit on uploads.

## Traefik

Traefik and Starr in one Compose file, with certificates from Let's Encrypt. Ports 80 and 443 of the machine must be free and reachable from the internet. Replace the name and the email address:

```yaml
services:
  traefik:
    image: traefik:v3
    container_name: traefik
    command:
      - --providers.docker=true
      - --providers.docker.exposedbydefault=false
      - --entrypoints.web.address=:80
      - --entrypoints.web.http.redirections.entrypoint.to=websecure
      - --entrypoints.websecure.address=:443
      - --entrypoints.websecure.transport.respondingtimeouts.readtimeout=1h
      - --certificatesresolvers.le.acme.email=you@example.com
      - --certificatesresolvers.le.acme.storage=/acme/acme.json
      - --certificatesresolvers.le.acme.httpchallenge.entrypoint=web
    ports:
      - "80:80"
      - "443:443"
    volumes:
      - /var/run/docker.sock:/var/run/docker.sock:ro
      - ./acme:/acme
    restart: unless-stopped

  starr:
    image: ghcr.io/bitoxo/starr:0.16.0
    container_name: starr
    user: "1000:1000"
    environment:
      - STARR_PUBLIC_URL=https://starr.example.com
      - STARR_BEHIND_PROXY=true
    volumes:
      - ./config:/config
    labels:
      - traefik.enable=true
      - traefik.http.routers.starr.rule=Host(`starr.example.com`)
      - traefik.http.routers.starr.entrypoints=websecure
      - traefik.http.routers.starr.tls.certresolver=le
      - traefik.http.services.starr.loadbalancer.server.port=7979
    restart: unless-stopped
```

If Traefik runs already, take only the service `starr`, use the names of your own entry point and certificate resolver, and put Starr in Traefik's Docker network. Take over the line with `readtimeout` as well: without it, Traefik breaks off [large uploads](#large-uploads) after 60 seconds.

Traefik sends the right headers without being told.

## Check that it works

1. Open `https://starr.example.com` and sign in.
2. Look at the log:

```sh
docker logs starr 2>&1 | grep STARR_
```

**You see** nothing. A line about `STARR_BEHIND_PROXY` or `STARR_PUBLIC_URL` says what doesn't fit; [Troubleshooting](/troubleshooting/#sign-in-fails-behind-a-reverse-proxy) explains each of them.

To watch Starr from outside, ask `https://starr.example.com/api/v1/health`: it answers 200, or 503 when the database doesn't respond. Docker's own health check runs inside the container and needs no published port.

## What Starr trusts

With `STARR_BEHIND_PROXY=true` Starr reads two headers:

- **`X-Forwarded-For`**, only the last address in it, the one your proxy added. Starr counts wrong passwords per address with it.
- **`X-Forwarded-Proto`**. On `https`, the cookies are marked as safe for HTTPS only.

It takes both only from a private address, such as a proxy on the same machine, in a Docker network or on your LAN. From a public address it ignores them. Don't rely on that: rootless Docker, and Docker's own forwarding of ports in some setups, make every visitor look like a private address. Only a closed port 7979 protects you then.

Set it to `true` only if nobody gets past the proxy. Otherwise a visitor who reaches port 7979 directly can write any address into the header and so avoid the limit on wrong passwords. Without the variable, all visitors share the proxy's address, and twenty wrong passwords from anyone close the sign-in for everyone for 15 minutes.

**Two proxies in a row**, such as Cloudflare in front of nginx: the last address is then that of the first proxy, not of the visitor. Let the proxy next to Starr work out the real one, for nginx with its `real_ip` module. Otherwise all visitors who come through the first proxy share the limit on wrong passwords.

## Large uploads

Members can upload their Spotify history as a file. The ZIP usually has a few dozen MB, and Starr accepts up to 1 GiB, only at `/api/v1/me/plays/import`.

- **nginx** refuses more than 1 MB unless told otherwise. The second `location` above raises that for this one address.
- **Traefik** has no limit on the size, but breaks off every request that takes longer than 60 seconds to arrive. On a slow line that hits a file of a few hundred MB. The line with `readtimeout` above raises it to an hour.
- **Caddy** has neither limit.
- **Cloudflare's proxy** allows 100 MB on its free plan.

## A LAN address beside the public one

At home you may want to open Starr without the way over the internet.

**The better way** is to keep the one address: let the DNS server of your network answer `starr.example.com` with the LAN address of your proxy. Nothing changes in Starr, and HTTPS works at home too.

**With a second address**, such as `http://192.168.1.10:7979`, Starr needs to know it, and the port must be open on that address:

```yaml
    environment:
      - STARR_PUBLIC_URL=https://starr.example.com
      - STARR_BEHIND_PROXY=true
      - STARR_ADDITIONAL_ORIGINS=http://192.168.1.10:7979
    ports:
      - "127.0.0.1:7979:7979"
      - "192.168.1.10:7979:7979"
```

This costs something: passwords cross your LAN unencrypted, and everyone on the LAN can get around the limit on wrong passwords, as described above. Links in emails still lead to the public address. The line "a request had no usable X-Forwarded-For" in the log is normal then: it comes from sign-ins past the proxy. Do this only in a network whose devices you trust.

Separate several addresses with commas. Each needs its scheme and, if it is not the usual one, its port.

## Headers your proxy adds

Starr sends its own security headers, among them a strict `Content-Security-Policy`. Don't set another one in the proxy: a browser obeys both, so yours can only forbid more.

If you have to set one, it must allow what Starr's own does. **From 0.17.0**, that includes `frame-src https://www.youtube-nocookie.com` if you [let trailers play in Starr](/categories/#let-trailers-play-in-starr). Otherwise members see a request to reload the page instead of the trailer, and reloading doesn't help.

Starr leaves `Strict-Transport-Security` to the proxy.

## Access logs

A proxy usually writes every address it is asked for into its log. If you use the private category, read [which paths to keep out of it](/configuration/#reverse-proxy-and-the-private-category).
