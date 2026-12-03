-- VeloDB Local Demo Seed (MySQL 8.4)
-- Databases: velodb_demo, velodb_analytics
-- Generates ~375k rows quickly using a digit cross-join table.

CREATE DATABASE IF NOT EXISTS velodb_demo CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;
CREATE DATABASE IF NOT EXISTS velodb_analytics CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;

USE velodb_demo;

CREATE TABLE IF NOT EXISTS customers (
  id BIGINT NOT NULL AUTO_INCREMENT,
  email VARCHAR(191) NOT NULL,
  full_name VARCHAR(120) NOT NULL,
  tier ENUM('free', 'pro', 'enterprise') NOT NULL DEFAULT 'free',
  status ENUM('active', 'pending', 'suspended') NOT NULL DEFAULT 'active',
  country CHAR(2) NOT NULL DEFAULT 'US',
  profile JSON NOT NULL,
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY (id),
  UNIQUE KEY uq_customers_email (email),
  KEY idx_customers_tier_status (tier, status),
  KEY idx_customers_created_at (created_at)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='Demo customers table';

CREATE TABLE IF NOT EXISTS products (
  id BIGINT NOT NULL AUTO_INCREMENT,
  sku VARCHAR(64) NOT NULL,
  title VARCHAR(180) NOT NULL,
  category VARCHAR(64) NOT NULL,
  price_cents INT NOT NULL,
  stock INT NOT NULL DEFAULT 0,
  attributes JSON NOT NULL,
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY (id),
  UNIQUE KEY uq_products_sku (sku),
  KEY idx_products_category (category)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='Demo product catalog';

CREATE TABLE IF NOT EXISTS orders (
  id BIGINT NOT NULL AUTO_INCREMENT,
  customer_id BIGINT NOT NULL,
  order_no VARCHAR(64) NOT NULL,
  amount_cents INT NOT NULL DEFAULT 0,
  status ENUM('paid', 'pending', 'failed', 'refunded') NOT NULL DEFAULT 'paid',
  payment_method VARCHAR(32) NOT NULL DEFAULT 'card',
  meta JSON NULL,
  created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY (id),
  UNIQUE KEY uq_orders_no (order_no),
  KEY idx_orders_customer_id (customer_id),
  KEY idx_orders_status_created (status, created_at),
  CONSTRAINT fk_orders_customer FOREIGN KEY (customer_id) REFERENCES customers(id) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='Demo orders table';

CREATE TABLE IF NOT EXISTS order_items (
  id BIGINT NOT NULL AUTO_INCREMENT,
  order_id BIGINT NOT NULL,
  product_id BIGINT NOT NULL,
  qty INT NOT NULL DEFAULT 1,
  unit_price_cents INT NOT NULL,
  PRIMARY KEY (id),
  KEY idx_order_items_order (order_id),
  KEY idx_order_items_product (product_id),
  CONSTRAINT fk_order_items_order FOREIGN KEY (order_id) REFERENCES orders(id) ON DELETE CASCADE,
  CONSTRAINT fk_order_items_product FOREIGN KEY (product_id) REFERENCES products(id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='Demo order line items';

CREATE TABLE IF NOT EXISTS event_logs (
  id BIGINT NOT NULL AUTO_INCREMENT,
  customer_id BIGINT NULL,
  event_type VARCHAR(64) NOT NULL,
  service VARCHAR(64) NOT NULL,
  status_code SMALLINT NOT NULL,
  duration_ms INT NOT NULL,
  context JSON NOT NULL,
  occurred_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY (id),
  KEY idx_event_logs_occurred (occurred_at),
  KEY idx_event_logs_type_service (event_type, service),
  KEY idx_event_logs_customer (customer_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='High-volume API/app event logs';

CREATE TABLE IF NOT EXISTS velodb_analytics.daily_rollup (
  metric_date DATE NOT NULL,
  region VARCHAR(32) NOT NULL,
  active_users INT NOT NULL,
  orders_count INT NOT NULL,
  revenue_cents BIGINT NOT NULL,
  p95_ms INT NOT NULL,
  PRIMARY KEY (metric_date, region)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

DROP TABLE IF EXISTS _seed_digits;
CREATE TABLE _seed_digits (d TINYINT NOT NULL PRIMARY KEY);
INSERT INTO _seed_digits VALUES (0),(1),(2),(3),(4),(5),(6),(7),(8),(9);

DROP PROCEDURE IF EXISTS _seed_velodb_demo;
DELIMITER $$
CREATE PROCEDURE _seed_velodb_demo()
BEGIN
  DECLARE existing_count BIGINT DEFAULT 0;
  SELECT COUNT(*) INTO existing_count FROM velodb_demo.customers;
  IF existing_count > 0 THEN
    SELECT CONCAT('MySQL velodb_demo already has ', existing_count, ' customers; skipping seed.') AS info;
  ELSE
    -- 1) 20,000 customers
    INSERT INTO velodb_demo.customers (id, email, full_name, tier, status, country, profile, created_at)
    SELECT
      n,
      CONCAT('customer_', n, '@', ELT(1 + (n % 5), 'acme.io', 'cloudcorp.dev', 'datatech.cn', 'fintech.uk', 'example.com')),
      CONCAT(ELT(1 + (n % 6), 'Alice', 'Bob', 'Charlie', 'Diana', 'Evan', 'Fiona'), ' ', ELT(1 + (n % 5), 'Chen', 'Wang', 'Smith', 'Miller', 'Kim'), ' #', n),
      ELT(1 + (n % 6), 'free', 'free', 'free', 'pro', 'pro', 'enterprise'),
      ELT(1 + (n % 6), 'active', 'active', 'active', 'active', 'pending', 'suspended'),
      ELT(1 + (n % 8), 'US', 'CN', 'UK', 'DE', 'JP', 'SG', 'CA', 'FR'),
      JSON_OBJECT('org', CONCAT('Org-', 1 + (n % 250)), 'seats', 1 + (n % 40), 'sso', (n % 4 = 0)),
      DATE_SUB(NOW(), INTERVAL (n % 365) DAY) - INTERVAL (n % 86400) SECOND
    FROM (
      SELECT 1 + a.d + b.d * 10 + c.d * 100 + d.d * 1000 + e.d * 10000 AS n
      FROM _seed_digits a
      CROSS JOIN _seed_digits b
      CROSS JOIN _seed_digits c
      CROSS JOIN _seed_digits d
      CROSS JOIN _seed_digits e
      WHERE e.d IN (0, 1)
    ) seq;

    -- 2) 2,000 products
    INSERT INTO velodb_demo.products (id, sku, title, category, price_cents, stock, attributes, created_at)
    SELECT
      n,
      CONCAT('MSKU-', LPAD(n, 6, '0')),
      CONCAT(ELT(1 + (n % 6), 'Cloud Cluster', 'NVMe Volume', 'AI Copilot', 'Audit Archive', 'Edge Proxy', 'Support Plan'), ' #', n),
      ELT(1 + (n % 5), 'compute', 'storage', 'license', 'network', 'support'),
      500 + ((n * 149) % 92000),
      (n * 19) % 1000,
      JSON_OBJECT('tier', ELT(1 + (n % 3), 'standard', 'high', 'ultra'), 'region', ELT(1 + (n % 3), 'us-east', 'ap-east', 'eu-west')),
      DATE_SUB(NOW(), INTERVAL (n % 300) DAY)
    FROM (
      SELECT 1 + a.d + b.d * 10 + c.d * 100 + d.d * 1000 AS n
      FROM _seed_digits a
      CROSS JOIN _seed_digits b
      CROSS JOIN _seed_digits c
      CROSS JOIN _seed_digits d
      WHERE d.d IN (0, 1)
    ) seq;

    -- 3) 80,000 orders
    INSERT INTO velodb_demo.orders (id, customer_id, order_no, amount_cents, status, payment_method, meta, created_at)
    SELECT
      n,
      1 + ((n * 7919) % 20000),
      CONCAT('MORD-2026-', LPAD(n, 7, '0')),
      1500 + ((n * 4999) % 260000),
      ELT(1 + (n % 7), 'paid', 'paid', 'paid', 'paid', 'pending', 'failed', 'refunded'),
      ELT(1 + (n % 4), 'card', 'stripe_ach', 'alipay', 'wire'),
      JSON_OBJECT('invoice', CONCAT('MINV-', LPAD(n, 7, '0')), 'currency', ELT(1 + (n % 3), 'USD', 'EUR', 'CNY')),
      DATE_SUB(NOW(), INTERVAL (n % 365) DAY) - INTERVAL (n % 86400) SECOND
    FROM (
      SELECT 1 + a.d + b.d * 10 + c.d * 100 + d.d * 1000 + e.d * 10000 AS n
      FROM _seed_digits a
      CROSS JOIN _seed_digits b
      CROSS JOIN _seed_digits c
      CROSS JOIN _seed_digits d
      CROSS JOIN _seed_digits e
      WHERE e.d < 8
    ) seq;

    -- 4) 150,000 order_items
    INSERT INTO velodb_demo.order_items (order_id, product_id, qty, unit_price_cents)
    SELECT
      1 + ((n - 1) % 80000),
      1 + ((n * 31) % 2000),
      1 + (n % 5),
      900 + ((n * 73) % 45000)
    FROM (
      SELECT 1 + a.d + b.d * 10 + c.d * 100 + d.d * 1000 + e.d * 10000 + f.d * 100000 AS n
      FROM _seed_digits a
      CROSS JOIN _seed_digits b
      CROSS JOIN _seed_digits c
      CROSS JOIN _seed_digits d
      CROSS JOIN _seed_digits e
      CROSS JOIN _seed_digits f
      WHERE f.d IN (0, 1)
    ) seq
    WHERE n <= 150000;

    -- 5) 120,000 event_logs
    INSERT INTO velodb_demo.event_logs (customer_id, event_type, service, status_code, duration_ms, context, occurred_at)
    SELECT
      1 + ((n * 104729) % 20000),
      ELT(1 + (n % 6), 'query.run', 'schema.read', 'export.csv', 'auth.login', 'row.patch', 'backup.create'),
      ELT(1 + (n % 4), 'api-gateway', 'query-engine', 'billing-worker', 'auth-service'),
      ELT(1 + (n % 5), 200, 200, 200, 429, 500),
      3 + ((n * 41) % 1200),
      JSON_OBJECT('rows', (n * 17) % 10000, 'cached', (n % 3 = 0)),
      DATE_SUB(NOW(), INTERVAL (n % 90) DAY) - INTERVAL (n % 86400) SECOND
    FROM (
      SELECT 1 + a.d + b.d * 10 + c.d * 100 + d.d * 1000 + e.d * 10000 + f.d * 100000 AS n
      FROM _seed_digits a
      CROSS JOIN _seed_digits b
      CROSS JOIN _seed_digits c
      CROSS JOIN _seed_digits d
      CROSS JOIN _seed_digits e
      CROSS JOIN _seed_digits f
      WHERE f.d IN (0, 1)
    ) seq
    WHERE n <= 120000;

    -- 6) 3,650 analytics rows (365 days x 10 regions)
    INSERT INTO velodb_analytics.daily_rollup (metric_date, region, active_users, orders_count, revenue_cents, p95_ms)
    SELECT
      DATE_SUB(CURDATE(), INTERVAL seq.n DAY),
      r.region,
      400 + ((seq.n * 17 + ASCII(r.region)) % 4000),
      60 + ((seq.n * 13 + ASCII(r.region)) % 800),
      180000 + ((seq.n * 9973 + ASCII(r.region) * 100) % 8500000),
      15 + ((seq.n * 5 + ASCII(r.region)) % 130)
    FROM (
      SELECT a.d + b.d * 10 + c.d * 100 AS n
      FROM _seed_digits a
      CROSS JOIN _seed_digits b
      CROSS JOIN _seed_digits c
    ) seq
    CROSS JOIN (
      SELECT 'us-east' AS region UNION ALL SELECT 'us-west' UNION ALL SELECT 'eu-west' UNION ALL
      SELECT 'eu-central' UNION ALL SELECT 'ap-east' UNION ALL SELECT 'ap-south' UNION ALL
      SELECT 'ap-northeast' UNION ALL SELECT 'sa-east' UNION ALL SELECT 'ca-central' UNION ALL SELECT 'me-south'
    ) r
    WHERE seq.n < 365;
  END IF;
END$$
DELIMITER ;

CALL _seed_velodb_demo();
DROP PROCEDURE IF EXISTS _seed_velodb_demo;
DROP TABLE IF EXISTS _seed_digits;
