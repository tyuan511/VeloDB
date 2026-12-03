// VeloDB Local Demo Seed (MongoDB)
// Database: velodb_demo
// Generates ~157k documents across users, products, orders, and telemetry_events.

const demoDb = db.getSiblingDB("velodb_demo");

if (demoDb.users.estimatedDocumentCount() > 0) {
  print(`MongoDB velodb_demo already has ${demoDb.users.estimatedDocumentCount()} users; skipping seed.`);
  quit(0);
}

const plans = ["free", "free", "free", "pro", "pro", "enterprise"];
const statuses = ["active", "active", "active", "active", "pending", "suspended"];
const countries = ["US", "CN", "UK", "DE", "JP", "SG", "CA", "FR"];
const domains = ["acme.io", "cloudcorp.dev", "datatech.cn", "fintech.uk", "example.com"];
const categories = ["compute", "storage", "license", "addon", "support", "networking"];
const orderStatuses = ["paid", "paid", "paid", "paid", "pending", "failed", "refunded"];
const events = ["query.execute", "table.inspect", "schema.diff", "dump.export", "user.login", "row.update"];
const services = ["api-gateway", "query-engine", "billing-worker", "auth-service"];
const baseTs = new Date("2026-12-03T10:00:00Z").getTime();

function insertBatches(coll, total, batchSize, buildDoc) {
  let batch = [];
  for (let i = 1; i <= total; i++) {
    batch.push(buildDoc(i));
    if (batch.length === batchSize || i === total) {
      coll.insertMany(batch, { ordered: false });
      batch = [];
    }
  }
}

// 1) 15,000 users
insertBatches(demoDb.users, 15000, 3000, (i) => ({
  _id: i,
  email: `mongo_user_${i}@${domains[i % domains.length]}`,
  name: `User ${i}`,
  plan: plans[i % plans.length],
  status: statuses[i % statuses.length],
  country: countries[i % countries.length],
  tags: [plans[i % plans.length], countries[i % countries.length], i % 4 === 0 ? "sso" : "standard"],
  profile: {
    org: `Org-${1 + (i % 250)}`,
    seats: 1 + (i % 50),
    sso: i % 4 === 0,
  },
  createdAt: new Date(baseTs - (i % 365) * 86400000),
}));
demoDb.users.createIndex({ email: 1 }, { unique: true });
demoDb.users.createIndex({ plan: 1, status: 1 });

// 2) 2,000 products
insertBatches(demoDb.products, 2000, 2000, (i) => ({
  _id: i,
  sku: `MGSKU-${String(i).padStart(6, "0")}`,
  name: `VeloDB Item #${i}`,
  category: categories[i % categories.length],
  priceCents: 500 + ((i * 137) % 95000),
  stock: (i * 17) % 1000,
  specs: {
    tier: i % 3 === 0 ? "ultra" : i % 2 === 0 ? "high" : "standard",
    region: i % 2 === 0 ? "us-east" : "ap-east",
  },
  createdAt: new Date(baseTs - (i % 300) * 86400000),
}));
demoDb.products.createIndex({ sku: 1 }, { unique: true });
demoDb.products.createIndex({ category: 1 });

// 3) 60,000 orders
insertBatches(demoDb.orders, 60000, 5000, (i) => {
  const prodId = 1 + ((i * 31) % 2000);
  const qty = 1 + (i % 4);
  const unitPrice = 1200 + ((i * 73) % 45000);
  return {
    _id: i,
    orderNo: `MGORD-2026-${String(i).padStart(7, "0")}`,
    userId: 1 + ((i * 7919) % 15000),
    amountCents: qty * unitPrice,
    status: orderStatuses[i % orderStatuses.length],
    currency: i % 4 === 0 ? "CNY" : i % 3 === 0 ? "EUR" : "USD",
    items: [
      { productId: prodId, qty: qty, unitPriceCents: unitPrice },
      { productId: 1 + ((prodId + 17) % 2000), qty: 1, unitPriceCents: 1900 },
    ],
    shipping: {
      country: countries[i % countries.length],
      express: i % 3 === 0,
    },
    createdAt: new Date(baseTs - (i % 365) * 86400000 - (i % 86400) * 1000),
  };
});
demoDb.orders.createIndex({ orderNo: 1 }, { unique: true });
demoDb.orders.createIndex({ userId: 1, createdAt: -1 });
demoDb.orders.createIndex({ status: 1 });

// 4) 80,000 telemetry_events
insertBatches(demoDb.telemetry_events, 80000, 5000, (i) => ({
  userId: 1 + ((i * 104729) % 15000),
  event: events[i % events.length],
  service: services[i % services.length],
  latencyMs: 4 + ((i * 37) % 1400),
  statusCode: i % 10 === 0 ? 500 : i % 7 === 0 ? 429 : 200,
  metadata: {
    rows: (i * 13) % 10000,
    cached: i % 3 === 0,
  },
  ts: new Date(baseTs - (i % 90) * 86400000 - (i % 86400) * 1000),
}));
demoDb.telemetry_events.createIndex({ ts: -1 });
demoDb.telemetry_events.createIndex({ service: 1, event: 1 });

print("MongoDB seed complete.");
