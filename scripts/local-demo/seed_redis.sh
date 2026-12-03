#!/usr/bin/env sh
# VeloDB Local Demo Seed (Redis)
# Designed to run inside the redis container or via `docker exec -i velodb-demo-redis sh`.

set -eu

DB_SIZE="$(redis-cli DBSIZE)"
if [ "${DB_SIZE}" -gt 0 ] && [ "${FORCE_RESET:-0}" != "1" ]; then
  echo "Redis db0 already has ${DB_SIZE} keys; skipping seed."
  exit 0
fi

if [ "${FORCE_RESET:-0}" = "1" ]; then
  redis-cli FLUSHALL >/dev/null
fi

awk '
function emit_resp(argc, argv,    i, out) {
  out = "*" argc "\r\n"
  for (i = 1; i <= argc; i++) {
    out = out "$" length(argv[i]) "\r\n" argv[i] "\r\n"
  }
  printf "%s", out
}
BEGIN {
  split("free,pro,enterprise", plans, ",")
  split("US,CN,UK,DE,JP,SG", countries, ",")
  split("query.run,login,export.csv,schema.diff", actions, ",")

  # 1) 5,000 user profile hashes + leaderboard zset
  for (i = 1; i <= 5000; i++) {
    plan = plans[1 + (i % 3)]
    country = countries[1 + (i % 6)]
    ltv = 1000 + ((i * 7919) % 500000)

    a[1] = "HSET"; a[2] = "user:profile:" i
    a[3] = "email"; a[4] = "user_" i "@acme.io"
    a[5] = "plan"; a[6] = plan
    a[7] = "country"; a[8] = country
    a[9] = "ltv_cents"; a[10] = ltv
    a[11] = "last_login"; a[12] = "2026-12-03T10:00:00Z"
    emit_resp(12, a)

    z[1] = "ZADD"; z[2] = "leaderboard:ltv"; z[3] = ltv; z[4] = "user:" i
    emit_resp(4, z)
  }

  # 2) 10,000 session strings with TTL
  for (i = 1; i <= 10000; i++) {
    s[1] = "SET"
    s[2] = "session:" i
    s[3] = sprintf("{\"userId\":%d,\"role\":\"%s\",\"ip\":\"10.0.%d.%d\"}", 1 + (i % 5000), plans[1 + (i % 3)], int(i / 250) % 250, 1 + (i % 250))
    s[4] = "EX"
    s[5] = "86400"
    emit_resp(5, s)
  }

  # 3) 2,000 product stock counters
  for (i = 1; i <= 2000; i++) {
    p[1] = "SET"; p[2] = "product:stock:" i; p[3] = (i * 17) % 1000
    emit_resp(3, p)
  }

  # 4) 3,000 rate limit counters with TTL
  for (i = 1; i <= 3000; i++) {
    r[1] = "SET"; r[2] = "ratelimit:api:" i; r[3] = 1 + (i % 120); r[4] = "EX"; r[5] = "3600"
    emit_resp(5, r)
  }

  # 5) 1,000 pending jobs + 200 dead-letter jobs (LIST)
  for (i = 1; i <= 1000; i++) {
    q[1] = "RPUSH"; q[2] = "queue:jobs:pending"
    q[3] = sprintf("{\"jobId\":\"job-%06d\",\"type\":\"export\",\"attempt\":%d}", i, i % 3)
    emit_resp(3, q)
  }
  for (i = 1; i <= 200; i++) {
    d[1] = "RPUSH"; d[2] = "queue:jobs:dead"
    d[3] = sprintf("{\"jobId\":\"dead-%05d\",\"error\":\"timeout\"}", i)
    emit_resp(3, d)
  }

  # 6) SETs
  for (i = 1; i <= 500; i++) {
    st[1] = "SADD"; st[2] = "tags:popular"; st[3] = "tag-" i
    emit_resp(3, st)
  }
  for (i = 1; i <= 50; i++) {
    sf[1] = "SADD"; sf[2] = "features:enabled"; sf[3] = "flag_" i
    emit_resp(3, sf)
  }

  # 7) 2,000 stream events
  for (i = 1; i <= 2000; i++) {
    xm[1] = "XADD"; xm[2] = "events:stream"; xm[3] = "*"
    xm[4] = "action"; xm[5] = actions[1 + (i % 4)]
    xm[6] = "user_id"; xm[7] = 1 + (i % 5000)
    xm[8] = "latency_ms"; xm[9] = 5 + ((i * 13) % 500)
    emit_resp(9, xm)
  }

  # 8) 1,000 cache keys in db 1
  sel[1] = "SELECT"; sel[2] = "1"
  emit_resp(2, sel)
  for (i = 1; i <= 1000; i++) {
    c[1] = "SET"; c[2] = "cache:page:" i
    c[3] = sprintf("{\"page\":%d,\"cachedAt\":\"2026-12-03T10:00:00Z\"}", i)
    c[4] = "EX"; c[5] = "7200"
    emit_resp(5, c)
  }
}
' | redis-cli --pipe
