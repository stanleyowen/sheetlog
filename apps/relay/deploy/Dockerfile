# syntax=docker/dockerfile:1
# Sheetlog relay: minimal, non-root, read-only. The panel is built before the image.
ARG NODE_IMAGE=node:26.13.1-alpine@sha256:6bd9ab43c0ec0190ca7b2d193906cb8b7edf6e7f4afa43ddeccd6452710bffb5

FROM ${NODE_IMAGE} AS deps
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci --omit=dev --ignore-scripts --no-audit --no-fund && npm cache clean --force

FROM ${NODE_IMAGE}
LABEL org.opencontainers.image.title="sheetlog-relay"
ENV NODE_ENV=production
RUN apk upgrade --no-cache \
 && rm -rf /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/corepack /usr/local/bin/npm /usr/local/bin/npx /usr/local/bin/corepack /opt/yarn-* /usr/local/bin/yarn /usr/local/bin/yarnpkg \
 && addgroup -S -g 10001 relay && adduser -S -D -H -u 10001 -G relay -s /sbin/nologin relay
WORKDIR /app
COPY --chown=root:root --chmod=a=rX package.json ./
COPY --chown=root:root --chmod=a=rX src ./src
COPY --chown=root:root --chmod=a=rX public ./public
COPY --from=deps --chown=root:root --chmod=a=rX /app/node_modules ./node_modules
USER 10001:10001
EXPOSE 8788
STOPSIGNAL SIGTERM
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 CMD wget -q -O /dev/null http://127.0.0.1:8788/healthz || exit 1
CMD ["node", "--disable-proto=delete", "--max-old-space-size=192", "src/index.ts"]
