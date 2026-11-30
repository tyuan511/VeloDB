def serve():
    classes = {
        "mongodb": MongoDatabase,
        "redis": RedisDatabase,
        "valkey": RedisDatabase,
        "elasticsearch": SearchDatabase,
        "opensearch": SearchDatabase,
        "dynamodb": DynamoDatabase,
        "firestore": FirestoreDatabase,
        "cosmosdb": CosmosDatabase,
        "neo4j": NeoDatabase,
        "cassandra": CassandraDatabase,
    }
    backend = None
    protocol = sys.stdout
    sys.stdout = sys.stderr
    for line in sys.stdin:
        req = {}
        try:
            req = json.loads(line)
            started = time.monotonic()
            if backend is None:
                backend = classes.get(req["driver"], SqlDatabase)(req)
            out = backend.dispatch(req["op"], req["args"] or {})
            if isinstance(out, dict) and "elapsed_ms" in out:
                out["elapsed_ms"] = (time.monotonic() - started) * 1000
            reply = {"result": out}
        except Exception as error:
            # Several driver exceptions include the original connection string.
            msg = str(error)
            uri = req.get("uri") if isinstance(req, dict) else None
            if uri:
                msg = msg.replace(uri, "<connection>")
                try:
                    from urllib.parse import parse_qsl

                    parsed = urlsplit(uri)
                    for secret in [
                        parsed.password,
                        *(v for _, v in parse_qsl(parsed.query)),
                    ]:
                        if secret:
                            msg = msg.replace(secret, "***").replace(
                                unquote(secret), "***"
                            )
                except ValueError:
                    pass
            reply = {"error": type(error).__name__ + ": " + msg[:1600]}
        print(
            json.dumps(reply, ensure_ascii=True, default=json_default),
            file=protocol,
            flush=True,
        )


if __name__ == "__main__":
    serve()
