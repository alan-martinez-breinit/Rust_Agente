# syntax=docker/dockerfile:1

# Imagen del agente: inicia sesión en Artus por cada CLIENTE_*, exporta su
# catálogo de cubos y evalúa el Criterio 1 («información actualizada») del cubo
# «Venta Autos» con la API de Artus de ese mismo cliente.
#
# Construir:
#   docker build -t rust-agente .
#
# Ejecutar (las credenciales nunca se hornean en la imagen):
#   docker run --rm --env-file .env \
#     -v "%CD%\salida_clientes:/app/salida_clientes" \
#     -v "%CD%\evaluacion:/app/evaluacion" \
#     rust-agente

# ---------- Etapa 1: compilación ----------
FROM rust:1-slim-bookworm AS compilacion

# Cabeceras y pkg-config para compilar openssl-sys (native-tls); la imagen
# slim de Rust no los trae.
RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /origen

# Se copian solo los manifiestos y se compila un main vacío para cachear las
# dependencias: si el código cambia, no se vuelven a compilar.
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src \
    && printf 'fn main() {}\n' > src/main.rs \
    && cargo build --release --locked \
    && rm -rf src

# Ahora el código real: solo se recompila este crate. El `touch` es
# imprescindible: los archivos copiados conservan la fecha del anfitrión, más
# vieja que el main de relleno, y Cargo se saltaría la recompilación.
COPY src ./src
RUN find src -type f -exec touch {} + \
    && cargo build --release --locked \
    && test -s target/release/rust_agente

# ---------- Etapa 2: ejecución ----------
FROM debian:bookworm-slim AS ejecucion

# OpenSSL (native-tls) y las CA del sistema: kpionline10.bitam.com usa
# cifrados DHE-RSA que rustls no soporta, así que la imagen necesita libssl3.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libssl3 \
    && rm -rf /var/lib/apt/lists/*

# Usuario sin privilegios: el proceso solo escribe en /app.
RUN useradd --system --create-home --uid 10001 --shell /usr/sbin/nologin agente

WORKDIR /app

COPY --from=compilacion /origen/target/release/rust_agente /usr/local/bin/rust_agente

# Las dos carpetas de salida se crean antes de bajar privilegios.
RUN mkdir -p /app/salida_clientes /app/evaluacion \
    && chown -R agente:agente /app

USER agente

# Los mensajes de progreso van sin buffer para verlos en `docker logs`.
ENV RUST_BACKTRACE=1

CMD ["rust_agente"]
