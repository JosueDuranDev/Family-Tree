# Árbol genealógico (Rust + MySQL)

## Arrancar con Docker

    DB_PASSWORD=una-clave-larga-sin-simbolos docker compose up --build

Abre http://127.0.0.1:8080 y crea una cuenta.

## Arrancar sin Docker

Necesitas Rust estable y MySQL 8. Crea la base de datos:

    CREATE DATABASE arbol CHARACTER SET utf8mb4;
    CREATE USER 'arbol'@'localhost' IDENTIFIED BY 'cambia-esta-clave';
    GRANT ALL ON arbol.* TO 'arbol'@'localhost';

Después:

    cp .env.example .env      # ajusta DATABASE_URL
    cargo run --release

Las tablas se crean solas al arrancar.

## Funciones

- Registro e inicio de sesión; cada usuario solo ve sus árboles.
- Personas con nacimiento y defunción; parejas con matrimonio.
- Vista de lista ordenable por fecha, nombre, ciudad o coordenadas geográficas.
- Fechas parciales o aproximadas: `12/05/1890`, `05/1890`, `1890`, `h. 1890`, `antes de 1900`, `después de 1900`.
- Fotografías y partidas en JPG, PNG, GIF, WEBP o PDF (15 MB por archivo).
- Importación y exportación GEDCOM 5.5.1. El ZIP incluye además las imágenes.
- Consanguinidad e incesto.

## Consanguinidad

El parentesco se guarda como un grafo, no como un árbol: se puede registrar cualquier
pareja o hijo entre parientes (hermanos, padre e hija, primos...). La aplicación marca
esas parejas con doble línea, indica el vínculo y calcula el coeficiente de
consanguinidad de los hijos (solo con filiación biológica). Lo único que rechaza es
que alguien sea antepasado de sí mismo.

## Importación

Siempre crea un árbol nuevo. Solo se importan nombre, sexo, nacimiento, defunción,
matrimonio, filiación, notas y archivos; el resto (bautismos, oficios, fuentes...) se
ignora y se avisa. Conserva tu archivo original.

## Orden geográfico de la lista

Al elegir «Ciudad» o «Geografía», la aplicación pide confirmación antes de
consultar los textos de lugar (nacimiento, matrimonio y defunción) mediante el
servicio configurado en `GEOCODER_URL`. No envía nombres ni identificadores del
árbol por separado; revisa que los propios textos de lugar no incluyan datos
personales. Por defecto usa Nominatim de OpenStreetMap para normalizar localidades
y obtener coordenadas. Las respuestas se guardan en la base de datos y las
consultas se limitan globalmente a menos de una por segundo. Los resultados no
encontrados también se guardan en caché.

Se muestra la atribución a OpenStreetMap en la lista. El servicio público de
Nominatim es adecuado para usos moderados y activados por el usuario; revisa su
[política de uso](https://operations.osmfoundation.org/policies/nominatim/).
Los datos de OpenStreetMap se distribuyen bajo la licencia ODbL.
Para cambiar de proveedor, configura `GEOCODER_URL` con un endpoint de búsqueda
compatible con Nominatim; para más volumen, usa un proxy o servicio propio.

## Antes de publicarlo en internet

- Ponlo detrás de un proxy con HTTPS (Caddy o nginx) y usa `SECURE_COOKIE=true`.
  Con nginx, sube `client_max_body_size` a 100m.
- Limita el registro de cuentas en el proxy: la aplicación solo frena los intentos de acceso.
- Haz copia de seguridad de la base de datos **y** de la carpeta de archivos.
- No incluye recuperación de contraseña ni árboles compartidos entre usuarios.

## Seguridad

Límites conocidos: el registro es libre y tras 10 contraseñas erróneas la cuenta queda
bloqueada 15 minutos, algo que un tercero puede provocar. Limita ambas cosas por IP en el proxy.
`cargo audit` avisa de `libsqlite3-sys`: figura en `Cargo.lock` como dependencia opcional
de SQLx para SQLite y no se compila en esta aplicación.

## Pruebas

    cargo test
    python3 tests/e2e.py      # con la aplicación en marcha (usa una base de pruebas)

## Estructura

    migrations/   esquema SQL
    src/          auth, trees, persons, media, transfer, gedcom, kinship, dates
    static/       interfaz web (HTML, CSS y JavaScript sin compilación)
docker start mysql
cargo run