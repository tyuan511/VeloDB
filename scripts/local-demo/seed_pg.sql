-- VeloDB Local Demo Seed (PostgreSQL)
-- Database: velodb_demo
-- Generates ~475k rows across public + analytics schemas in a few seconds.

CREATE SCHEMA IF NOT EXISTS analytics;

DO $$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'user_status') THEN
    CREATE TYPE public.user_status AS ENUM ('active', 'pending', 'suspended');
  END IF;
END$$;

CREATE TABLE IF NOT EXISTS public.users (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  email text NOT NULL UNIQUE,
  username text NOT NULL,
  plan text NOT NULL DEFAULT 'free' CHECK (plan IN ('free', 'pro', 'enterprise')),
  status public.user_status NOT NULL DEFAULT 'active',
  country text NOT NULL DEFAULT 'US',
  metadata jsonb NOT NULL DEFAULT '{}'::jsonb,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_users_metadata_gin ON public.users USING gin (metadata);
CREATE INDEX IF NOT EXISTS idx_users_plan_status ON public.users (plan, status);
CREATE INDEX IF NOT EXISTS idx_users_created_at ON public.users (created_at DESC);

CREATE TABLE IF NOT EXISTS public.products (
  id bigserial PRIMARY KEY,
  sku text NOT NULL UNIQUE,
  name text NOT NULL,
  category text NOT NULL,
  price_cents int4 NOT NULL CHECK (price_cents >= 0),
  stock int4 NOT NULL DEFAULT 0,
  specs jsonb NOT NULL DEFAULT '{}'::jsonb,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_products_category ON public.products (category);

CREATE TABLE IF NOT EXISTS public.orders (
  id bigserial PRIMARY KEY,
  user_id uuid NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
  order_no text NOT NULL UNIQUE,
  amount_cents int4 NOT NULL DEFAULT 0,
  status text NOT NULL DEFAULT 'paid' CHECK (status IN ('paid', 'pending', 'failed', 'refunded')),
  channel text NOT NULL DEFAULT 'web',
  metadata jsonb DEFAULT '{}'::jsonb,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_orders_user_id ON public.orders (user_id);
CREATE INDEX IF NOT EXISTS idx_orders_created ON public.orders (created_at DESC);
CREATE INDEX IF NOT EXISTS idx_orders_status ON public.orders (status);

CREATE TABLE IF NOT EXISTS public.order_items (
  id bigserial PRIMARY KEY,
  order_id bigint NOT NULL REFERENCES public.orders(id) ON DELETE CASCADE,
  product_id bigint NOT NULL REFERENCES public.products(id),
  quantity int4 NOT NULL CHECK (quantity > 0),
  unit_price_cents int4 NOT NULL CHECK (unit_price_cents >= 0)
);

CREATE INDEX IF NOT EXISTS idx_order_items_order_id ON public.order_items (order_id);
CREATE INDEX IF NOT EXISTS idx_order_items_product_id ON public.order_items (product_id);

CREATE TABLE IF NOT EXISTS public.audit_logs (
  id bigserial PRIMARY KEY,
  user_id uuid REFERENCES public.users(id) ON DELETE SET NULL,
  action text NOT NULL,
  resource_type text NOT NULL,
  resource_id text NOT NULL,
  ip_addr inet NOT NULL,
  latency_ms int4 NOT NULL,
  payload jsonb NOT NULL DEFAULT '{}'::jsonb,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_audit_logs_created_at ON public.audit_logs (created_at DESC);
CREATE INDEX IF NOT EXISTS idx_audit_logs_action ON public.audit_logs (action, resource_type);
CREATE INDEX IF NOT EXISTS idx_audit_logs_user_id ON public.audit_logs (user_id);

CREATE TABLE IF NOT EXISTS analytics.daily_metrics (
  metric_date date NOT NULL,
  region text NOT NULL,
  active_users int4 NOT NULL,
  new_signups int4 NOT NULL,
  orders_count int4 NOT NULL,
  revenue_cents bigint NOT NULL,
  p95_latency_ms int4 NOT NULL,
  PRIMARY KEY (metric_date, region)
);

-- Seed only when public.users is empty
DO $$
DECLARE
  existing_count bigint;
BEGIN
  SELECT count(*) INTO existing_count FROM public.users;
  IF existing_count > 0 THEN
    RAISE NOTICE 'PostgreSQL velodb_demo already has % users; skipping seed.', existing_count;
    RETURN;
  END IF;

  -- 1) 20,000 users (first 6 match VeloDB prototype rows)
  INSERT INTO public.users (id, email, username, plan, status, country, metadata, created_at)
  VALUES
    (md5('user-1')::uuid, 'linus@kernel.org', 'torvalds', 'enterprise', 'active', 'US', '{"org":"Linux Foundation","seats":120,"sso":true}'::jsonb, now() - interval '52 days'),
    (md5('user-2')::uuid, 'ada@analytical.io', 'ada_lovelace', 'pro', 'active', 'UK', '{"org":"Babbage Labs","seats":12,"beta":true}'::jsonb, now() - interval '46 days'),
    (md5('user-3')::uuid, 'grace@cobol.dev', 'grace_hopper', 'pro', 'pending', 'US', '{"org":"Navy Systems","region":"us-east"}'::jsonb, now() - interval '32 days'),
    (md5('user-4')::uuid, 'alan@bletchley.uk', 'aturing', 'enterprise', 'active', 'UK', '{"org":"Enigma AI","seats":64,"mfa":true}'::jsonb, now() - interval '29 days'),
    (md5('user-5')::uuid, 'test_bot@spam.net', 'spam_bot', 'free', 'suspended', 'DE', '{"flagged":true}'::jsonb, now() - interval '22 days'),
    (md5('user-6')::uuid, 'margaret@apollo.nasa', 'm_hamilton', 'enterprise', 'active', 'US', '{"org":"MIT Instrumentation","priority":"p0","sso":true}'::jsonb, now() - interval '13 days');

  INSERT INTO public.users (id, email, username, plan, status, country, metadata, created_at)
  SELECT
    md5('user-' || g::text)::uuid,
    'user_' || g::text || '@' || (ARRAY['acme.io','cloudcorp.dev','datatech.cn','fintech.uk','example.com'])[1 + (g % 5)],
    'user_' || g::text,
    (ARRAY['free','free','free','pro','pro','enterprise'])[1 + (g % 6)],
    (ARRAY['active','active','active','active','pending','suspended'])[1 + (g % 6)]::public.user_status,
    (ARRAY['US','CN','UK','DE','JP','SG','CA','FR'])[1 + (g % 8)],
    jsonb_build_object(
      'org', 'Org-' || (1 + (g % 250))::text,
      'seats', 1 + (g % 50),
      'sso', (g % 4 = 0),
      'beta', (g % 7 = 0)
    ),
    now() - ((g % 365) || ' days')::interval - ((g % 86400) || ' seconds')::interval
  FROM generate_series(7::bigint, 20000::bigint) AS g;

  -- 2) 2,000 products
  INSERT INTO public.products (id, sku, name, category, price_cents, stock, specs, created_at)
  SELECT
    g,
    'SKU-' || lpad(g::text, 6, '0'),
    (ARRAY['VeloDB Pro Seat','NVMe Storage Pack','Cluster Node','AI Query Copilot','Audit Log Retention','SSO Add-on','Snapshot Backup','GPU Worker'])[1 + (g % 8)] || ' #' || g::text,
    (ARRAY['compute','storage','license','addon','support','networking'])[1 + (g % 6)],
    (500 + ((g * 137) % 95000)),
    (g * 17) % 1000,
    jsonb_build_object('tier', (ARRAY['standard','high','ultra'])[1 + (g % 3)], 'region', (ARRAY['us-east','ap-southeast','eu-central'])[1 + (g % 3)]),
    now() - ((g % 300) || ' days')::interval
  FROM generate_series(1::bigint, 2000::bigint) AS g;
  PERFORM setval(pg_get_serial_sequence('public.products', 'id'), 2000);

  -- 3) 100,000 orders
  INSERT INTO public.orders (id, user_id, order_no, amount_cents, status, channel, metadata, created_at)
  SELECT
    g,
    md5('user-' || (1 + ((g * 7919) % 20000))::text)::uuid,
    'ORD-2026-' || lpad(g::text, 7, '0'),
    1900 + ((g * 4999) % 290000),
    (ARRAY['paid','paid','paid','paid','pending','failed','refunded'])[1 + (g % 7)],
    (ARRAY['web','api','ios','android'])[1 + (g % 4)],
    jsonb_build_object(
      'invoice', 'INV-2026-' || lpad(g::text, 7, '0'),
      'currency', (ARRAY['USD','USD','EUR','CNY'])[1 + (g % 4)],
      'retry', g % 3
    ),
    now() - ((g % 365) || ' days')::interval - ((g % 86400) || ' seconds')::interval
  FROM generate_series(1::bigint, 100000::bigint) AS g;
  PERFORM setval(pg_get_serial_sequence('public.orders', 'id'), 100000);

  -- 4) 200,000 order_items
  INSERT INTO public.order_items (order_id, product_id, quantity, unit_price_cents)
  SELECT
    1 + ((g - 1) / 2),
    1 + ((g * 31) % 2000),
    1 + (g % 5),
    900 + ((g * 73) % 45000)
  FROM generate_series(1::bigint, 200000::bigint) AS g;

  -- 5) 150,000 audit_logs
  INSERT INTO public.audit_logs (user_id, action, resource_type, resource_id, ip_addr, latency_ms, payload, created_at)
  SELECT
    md5('user-' || (1 + ((g * 104729) % 20000))::text)::uuid,
    (ARRAY['query.execute','table.inspect','schema.diff','dump.export','user.login','apikey.rotate','row.update'])[1 + (g % 7)],
    (ARRAY['connection','table','query','user','backup'])[1 + (g % 5)],
    'res_' || (g % 5000)::text,
    ('10.' || ((g / 65536) % 250)::text || '.' || ((g / 256) % 250)::text || '.' || (1 + (g % 250))::text)::inet,
    2 + ((g * 37) % 1450),
    jsonb_build_object('rows', (g * 13) % 10000, 'cached', (g % 3 = 0)),
    now() - ((g % 90) || ' days')::interval - ((g % 86400) || ' seconds')::interval
  FROM generate_series(1::bigint, 150000::bigint) AS g;

  -- 6) 3,650 analytics.daily_metrics (365 days x 10 regions)
  INSERT INTO analytics.daily_metrics (metric_date, region, active_users, new_signups, orders_count, revenue_cents, p95_latency_ms)
  SELECT
    (current_date - d)::date,
    r,
    500 + ((d * 19 + ascii(r)) % 4500),
    20 + ((d * 7 + ascii(r)) % 280),
    80 + ((d * 13 + ascii(r)) % 920),
    250000 + ((d * 9973 + ascii(r) * 100) % 9500000),
    18 + ((d * 3 + ascii(r)) % 140)
  FROM generate_series(0, 364) AS d
  CROSS JOIN unnest(ARRAY['us-east','us-west','eu-west','eu-central','ap-east','ap-south','ap-northeast','sa-east','ca-central','me-south']) AS r;

  ANALYZE;
END$$;
