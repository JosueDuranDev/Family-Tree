"""Prueba de extremo a extremo contra un servidor en marcha: python3 tests/e2e.py [URL]"""
import base64, http.cookiejar, io, json, sys, time, urllib.request, zipfile

BASE = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080"
PNG = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhWmjHwAAAABJRU5ErkJggg==")

def client():
    opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
    def call(path, method="GET", body=None, files=None, expect=200, header=True):
        headers = {"X-Arbol": "1"} if header else {}
        data = None
        if files is not None:
            b = "----arbolboundary"
            data = b""
            for k, v in files.items():
                extra = f'; filename="{v[0]}"' if isinstance(v, tuple) else ""
                payload = v[1] if isinstance(v, tuple) else str(v).encode()
                data += f'--{b}\r\nContent-Disposition: form-data; name="{k}"{extra}\r\n\r\n'.encode() + payload + b"\r\n"
            data += f"--{b}--\r\n".encode()
            headers["Content-Type"] = "multipart/form-data; boundary=" + b
        elif body is not None:
            data = json.dumps(body).encode()
            headers["Content-Type"] = "application/json"
        try:
            r = opener.open(urllib.request.Request(BASE + "/api" + path, data, headers, method=method))
            status, raw, ctype = r.status, r.read(), r.headers.get("Content-Type", "")
        except urllib.error.HTTPError as e:
            status, raw, ctype = e.code, e.read(), e.headers.get("Content-Type", "")
        assert status == expect, f"{method} {path}: {status} != {expect}: {raw[:300]}"
        return json.loads(raw) if ctype.startswith("application/json") else raw
    return call

stamp = int(time.time() * 1000)
a, b = client(), client()
mail = f"a{stamp}@ejemplo.es"
a("/trees", expect=401)
a("/geocode?place=M%C3%A1laga", expect=401)
a("/register", "POST", {"email": mail, "password": "corta"}, expect=400)
a("/register", "POST", {"email": mail, "password": "contraseña-larga"})
b("/register", "POST", {"email": mail, "password": "contraseña-larga"}, expect=409)
b("/register", "POST", {"email": "b" + mail, "password": "contraseña-larga"})
a("/logout", "POST", {})
a("/me", expect=401)
a("/login", "POST", {"email": mail, "password": "incorrecta"}, expect=401)
a("/login", "POST", {"email": mail, "password": "contraseña-larga"})
a("/trees", "POST", {"name": "x"}, header=False, expect=403)
a("/trees", "POST", {"name": "x" * 300_000}, expect=413)

t = a("/trees", "POST", {"name": "Familia Pérez"})["id"]
def person(given, sex, parents=(), expect=200, **extra):
    body = {"given_name": given, "surname": "Pérez", "sex": sex, "parents": [{"id": p, "kind": "birth"} for p in parents], **extra}
    r = a(f"/trees/{t}/persons", "POST", body, expect=expect)
    return r.get("id")

juan = person("Juan", "M", birth_date="h. 1870", death_date="03/1940", birth_place="Málaga")
ana = person("Ana", "F", birth_date="12/05/1875")
eva = person("Eva", "F", [juan, ana], birth_date="1896")
luis = person("Luis", "M", [juan, eva], birth_date="1915")        # padre e hija
rosa = person("Rosa", "F", [juan, ana], birth_date="1898")
pablo = person("Pablo", "M", [juan, ana], birth_date="1900")
nora = person("Nora", "F", [rosa, pablo], birth_date="1920")      # hermanos
person("Mal", "M", birth_date="31/02/1900", expect=400)
person("Tres", "M", [juan, ana, eva], expect=400)

# Ciclo: Juan no puede ser hijo de su nieto. La transacción no debe dejar rastro.
a(f"/trees/{t}/persons/{juan}", "PUT", {"given_name": "Cambiado", "parents": [{"id": luis}]}, expect=400)

def union(x, y, **extra):
    return a(f"/trees/{t}/unions", "POST", {"partner_a": x, "partner_b": y, **extra})["id"]
u1 = union(juan, ana, married=True, marriage_date="3/6/1894", marriage_place="Sevilla")
u2 = union(juan, eva)
u3 = union(rosa, pablo, married=True)
a(f"/trees/{t}/unions", "POST", {"partner_a": juan, "partner_b": juan}, expect=400)

def upload(target, ident, kind, data=PNG, expect=200):
    return a(f"/trees/{t}/media", "POST", files={target: ident, "kind": kind, "title": kind, "file": ("x.png", data)}, expect=expect)
m1 = upload("person_id", juan, "birth_cert")["id"]
upload("person_id", juan, "photo")
upload("union_id", u1, "marriage_cert", b"%PDF-1.4\n%%EOF")
upload("person_id", juan, "photo", b"<svg onload=alert(1)>", expect=400)

g = a(f"/trees/{t}")
p = {x["id"]: x for x in g["persons"]}
assert p[juan]["given_name"] == "Juan" and p[juan]["birth_text"] == "h. 1870" and p[juan]["deceased"]
assert p[luis]["inbreeding"] == 0.25 and p[nora]["inbreeding"] == 0.25 and p[eva]["inbreeding"] == 0
k = {u["id"]: u["kinship"] for u in g["unions"]}
assert k == {u1: None, u2: "progenitor e hijo/a", u3: "hermanos"}, k

linked_parent = a(f"/trees/{t}/persons", "POST", {
    "given_name": "Progenitor", "relation": {"type": "parent", "person_id": ana, "kind": "adopted"}
})["id"]
linked_partner = a(f"/trees/{t}/persons", "POST", {
    "given_name": "Pareja", "relation": {"type": "partner", "person_id": juan}
})["id"]
a(f"/trees/{t}/persons", "POST", {
    "given_name": "No debe persistir", "parents": [{"id": luis}],
    "relation": {"type": "parent", "person_id": juan}
}, expect=400)
a(f"/trees/{t}/persons", "POST", {
    "given_name": "Tampoco debe persistir", "relation": {"type": "parent", "person_id": 999999999}
}, expect=404)
g = a(f"/trees/{t}")
assert {"parent_id": linked_parent, "child_id": ana, "kind": "adopted"} in g["links"]
assert any({u["partner_a"], u["partner_b"]} == {juan, linked_partner} for u in g["unions"])
assert not any(p["given_name"] in {"No debe persistir", "Tampoco debe persistir"} for p in g["persons"])

# Aislamiento entre usuarios
for path, method, body in [(f"/trees/{t}", "GET", None), (f"/trees/{t}", "DELETE", {}), (f"/media/{m1}", "GET", None),
                           (f"/trees/{t}/export", "GET", None), (f"/trees/{t}/persons", "POST", {"given_name": "Intruso"}),
                           (f"/trees/{t}/persons/{juan}", "DELETE", {})]:
    b(path, method, body, expect=404)
other = b("/trees", "POST", {"name": "Otro"})["id"]
b(f"/trees/{other}/persons", "POST", {"given_name": "X", "parents": [{"id": juan}]}, expect=404)
b(f"/trees/{other}/unions", "POST", {"partner_a": juan, "partner_b": ana}, expect=404)
assert a(f"/media/{m1}") == PNG

# Exportar e importar: ZIP (con imágenes) y GEDCOM solo
z = a(f"/trees/{t}/export?format=zip")
names = zipfile.ZipFile(io.BytesIO(z)).namelist()
assert len(names) == 4 and "arbol.ged" in names, names

def shape(tid):
    g = a(f"/trees/{tid}")
    name = {x["id"]: x["given_name"] for x in g["persons"]}
    return (sorted((x["given_name"], x["birth_date"], x["death_date"], x["birth_place"], x["deceased"]) for x in g["persons"]),
            sorted((name[l["parent_id"]], name[l["child_id"]], l["kind"]) for l in g["links"]),
            sorted((tuple(sorted([name[u["partner_a"]], name[u["partner_b"]]])), u["married"], u["marriage_date"]) for u in g["unions"]),
            sorted(m["kind"] for m in g["media"]))

r = a("/import", "POST", files={"file": ("copia.zip", z)})
assert r["files"] == 3 and not r["warnings"], r
assert shape(r["id"]) == shape(t), (shape(r["id"]), shape(t))
ged = a(f"/trees/{t}/export?format=ged")
r2 = a("/import", "POST", files={"file": ("copia.ged", ged)})
assert shape(r2["id"])[:3] == shape(t)[:3]
a("/import", "POST", files={"file": ("x.ged", b"basura")}, expect=400)
a("/import", "POST", files={"file": ("x.zip", b"PK-roto")}, expect=400)

# Borrados en cascada
a(f"/trees/{r['id']}", "DELETE", {})
a(f"/trees/{r2['id']}", "DELETE", {})
a(f"/trees/{t}/persons/{ana}", "DELETE", {})
g = a(f"/trees/{t}")
assert u1 not in [u["id"] for u in g["unions"]] and "marriage_cert" not in [m["kind"] for m in g["media"]]
print("E2E: todo correcto")
