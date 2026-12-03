#!/usr/bin/env bash
# Start and seed VeloDB local demo databases (PostgreSQL, MySQL, Redis, MongoDB) via Docker.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEMO_DIR="${SCRIPT_DIR}/local-demo"
COMPOSE_FILE="${DEMO_DIR}/docker-compose.yml"

export VELODB_DEMO_PASSWORD="${VELODB_DEMO_PASSWORD:-velodb_demo}"
export VELODB_PG_USER="${VELODB_PG_USER:-velo}"
export VELODB_PG_DB="${VELODB_PG_DB:-velodb_demo}"
export VELODB_PG_PORT="${VELODB_PG_PORT:-15432}"
export VELODB_MYSQL_DB="${VELODB_MYSQL_DB:-velodb_demo}"
export VELODB_MYSQL_PORT="${VELODB_MYSQL_PORT:-13306}"
export VELODB_MYSQL_PASSWORD="${VELODB_MYSQL_PASSWORD:-${VELODB_DEMO_PASSWORD}}"
export VELODB_REDIS_PORT="${VELODB_REDIS_PORT:-16379}"
export VELODB_MONGO_USER="${VELODB_MONGO_USER:-velo}"
export VELODB_MONGO_DB="${VELODB_MONGO_DB:-velodb_demo}"
export VELODB_MONGO_PASSWORD="${VELODB_MONGO_PASSWORD:-${VELODB_DEMO_PASSWORD}}"
export VELODB_MONGO_PORT="${VELODB_MONGO_PORT:-17017}"

RESET=0
NO_SEED=0
DOWN_ONLY=0
SERVICES_ARG="pg,mysql,redis,mongo"

usage() {
  cat <<EOF
Usage: $(basename "$0") [options]

Start and seed VeloDB's 4 local Docker test databases:
  - PostgreSQL (127.0.0.1:${VELODB_PG_PORT}, db=${VELODB_PG_DB}, user=${VELODB_PG_USER})
  - MySQL      (127.0.0.1:${VELODB_MYSQL_PORT}, db=${VELODB_MYSQL_DB}, user=root)
  - Redis      (127.0.0.1:${VELODB_REDIS_PORT}, db=0/1)
  - MongoDB    (127.0.0.1:${VELODB_MONGO_PORT}, db=${VELODB_MONGO_DB}, user=${VELODB_MONGO_USER})

Options:
  --reset              Remove containers and volumes before starting and seeding
  --no-seed            Start containers only, skip seeding
  --only LIST          Comma-separated subset of: pg,mysql,redis,mongo
  --down               Stop containers (combine with --reset to also remove volumes)
  -h, --help           Show this help message

Environment overrides:
  VELODB_DEMO_PASSWORD Default password for pg/mysql/mongo (default: velodb_demo)
  VELODB_PG_PORT       Host port for PostgreSQL (default: 15432)
  VELODB_MYSQL_PORT    Host port for MySQL (default: 13306)
  VELODB_REDIS_PORT    Host port for Redis (default: 16379)
  VELODB_MONGO_PORT    Host port for MongoDB (default: 17017)
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --reset)
      RESET=1
      shift
      ;;
    --no-seed)
      NO_SEED=1
      shift
      ;;
    --only)
      SERVICES_ARG="${2:-}"
      if [[ -z "$SERVICES_ARG" ]]; then
        echo "Error: --only requires a comma-separated list (e.g. pg,mysql)" >&2
        exit 1
      fi
      shift 2
      ;;
    --down)
      DOWN_ONLY=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage
      exit 1
      ;;
  esac
done

if ! command -v docker >/dev/null 2>&1; then
  echo "Error: docker CLI not found in PATH." >&2
  exit 1
fi

if docker compose version >/dev/null 2>&1; then
  COMPOSE_CMD=(docker compose -f "${COMPOSE_FILE}")
elif command -v docker-compose >/dev/null 2>&1; then
  COMPOSE_CMD=(docker-compose -f "${COMPOSE_FILE}")
else
  echo "Error: neither 'docker compose' nor 'docker-compose' is available." >&2
  exit 1
fi

IFS=',' read -r -a SERVICES <<< "${SERVICES_ARG}"
for svc in "${SERVICES[@]}"; do
  case "$svc" in
    pg|mysql|redis|mongo) ;;
    *)
      echo "Error: invalid service '$svc' (expected one of: pg, mysql, redis, mongo)" >&2
      exit 1
      ;;
  esac
done

if [[ "$DOWN_ONLY" -eq 1 ]]; then
  if [[ "$RESET" -eq 1 ]]; then
    echo "Stopping containers and removing volumes..."
    "${COMPOSE_CMD[@]}" down -v
  else
    echo "Stopping containers..."
    "${COMPOSE_CMD[@]}" down
  fi
  exit 0
fi

if [[ "$RESET" -eq 1 ]]; then
  echo "Resetting local demo containers and volumes..."
  "${COMPOSE_CMD[@]}" down -v --remove-orphans
fi

echo "Starting containers (${SERVICES[*]}) and waiting for healthchecks..."
"${COMPOSE_CMD[@]}" up -d --wait "${SERVICES[@]}"

if [[ "$NO_SEED" -eq 1 ]]; then
  echo "Containers are up (--no-seed specified)."
  exit 0
fi

seed_pg() {
  echo "[1/4] Seeding PostgreSQL (${VELODB_PG_DB} on 127.0.0.1:${VELODB_PG_PORT})..."
  docker exec -i velodb-demo-pg psql -v ON_ERROR_STOP=1 -U "${VELODB_PG_USER}" -d "${VELODB_PG_DB}" < "${DEMO_DIR}/seed_pg.sql"
  docker exec velodb-demo-pg psql -U "${VELODB_PG_USER}" -d "${VELODB_PG_DB}" -c "
    SELECT 'public.users' AS table_name, count(*) AS rows FROM public.users
    UNION ALL SELECT 'public.products', count(*) FROM public.products
    UNION ALL SELECT 'public.orders', count(*) FROM public.orders
    UNION ALL SELECT 'public.order_items', count(*) FROM public.order_items
    UNION ALL SELECT 'public.audit_logs', count(*) FROM public.audit_logs
    UNION ALL SELECT 'analytics.daily_metrics', count(*) FROM analytics.daily_metrics
    ORDER BY table_name;
  "
}

seed_mysql() {
  echo "[2/4] Seeding MySQL (${VELODB_MYSQL_DB} on 127.0.0.1:${VELODB_MYSQL_PORT})..."
  # Wait briefly in case mysql healthcheck passed right before root password initialization finished
  local ready=0
  for _ in $(seq 1 15); do
    if docker exec -e MYSQL_PWD="${VELODB_MYSQL_PASSWORD}" velodb-demo-mysql mysql -u root -e "SELECT 1" >/dev/null 2>&1; then
      ready=1
      break
    fi
    sleep 1
  done
  if [[ "$ready" -ne 1 ]]; then
    echo "Error: failed to authenticate to MySQL as root." >&2
    return 1
  fi
  docker exec -i -e MYSQL_PWD="${VELODB_MYSQL_PASSWORD}" velodb-demo-mysql mysql -u root < "${DEMO_DIR}/seed_mysql.sql"
  docker exec -e MYSQL_PWD="${VELODB_MYSQL_PASSWORD}" velodb-demo-mysql mysql -u root -e "
    SELECT 'velodb_demo.customers' AS table_name, COUNT(*) AS \`rows\` FROM velodb_demo.customers
    UNION ALL SELECT 'velodb_demo.products', COUNT(*) FROM velodb_demo.products
    UNION ALL SELECT 'velodb_demo.orders', COUNT(*) FROM velodb_demo.orders
    UNION ALL SELECT 'velodb_demo.order_items', COUNT(*) FROM velodb_demo.order_items
    UNION ALL SELECT 'velodb_demo.event_logs', COUNT(*) FROM velodb_demo.event_logs
    UNION ALL SELECT 'velodb_analytics.daily_rollup', COUNT(*) FROM velodb_analytics.daily_rollup;
  "
}

seed_redis() {
  echo "[3/4] Seeding Redis (127.0.0.1:${VELODB_REDIS_PORT})..."
  docker exec -i -e FORCE_RESET="${RESET}" velodb-demo-redis sh < "${DEMO_DIR}/seed_redis.sh"
  echo "Redis db0 keys: $(docker exec velodb-demo-redis redis-cli -n 0 DBSIZE)"
  echo "Redis db1 keys: $(docker exec velodb-demo-redis redis-cli -n 1 DBSIZE)"
}

seed_mongo() {
  echo "[4/4] Seeding MongoDB (${VELODB_MONGO_DB} on 127.0.0.1:${VELODB_MONGO_PORT})..."
  docker exec -i velodb-demo-mongo mongosh --quiet \
    "mongodb://${VELODB_MONGO_USER}:${VELODB_MONGO_PASSWORD}@127.0.0.1:27017/admin?authSource=admin" \
    < "${DEMO_DIR}/seed_mongo.js"
  docker exec velodb-demo-mongo mongosh --quiet \
    "mongodb://${VELODB_MONGO_USER}:${VELODB_MONGO_PASSWORD}@127.0.0.1:27017/${VELODB_MONGO_DB}?authSource=admin" \
    --eval '
      ["users", "products", "orders", "telemetry_events"].forEach((c) => {
        print(`velodb_demo.${c}: ${db.getCollection(c).estimatedDocumentCount()} docs`);
      });
    '
}

for svc in "${SERVICES[@]}"; do
  case "$svc" in
    pg) seed_pg ;;
    mysql) seed_mysql ;;
    redis) seed_redis ;;
    mongo) seed_mongo ;;
  esac
done

cat <<EOF

All selected local demo databases are running and seeded:
  PostgreSQL : postgres://${VELODB_PG_USER}@127.0.0.1:${VELODB_PG_PORT}/${VELODB_PG_DB} (password: ${VELODB_PG_PASSWORD:-${VELODB_DEMO_PASSWORD}}, auth: trust)
  MySQL      : mysql://root@127.0.0.1:${VELODB_MYSQL_PORT}/${VELODB_MYSQL_DB} (password: ${VELODB_MYSQL_PASSWORD})
  Redis      : redis://127.0.0.1:${VELODB_REDIS_PORT}/0
  MongoDB    : mongodb://${VELODB_MONGO_USER}:${VELODB_MONGO_PASSWORD}@127.0.0.1:${VELODB_MONGO_PORT}/${VELODB_MONGO_DB}?authSource=admin
EOF
