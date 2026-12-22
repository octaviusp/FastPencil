# Optimización

Qué hizo más rápido a FastPencil, qué no sirvió y cómo medirlo. Los resultados contra OpenPencil están en `BENCHMARKS.md`. Tiempos en un M5 Pro, con caché de disco caliente.

## Primero eliminar trabajo repetido, después paralelizar
- **Cuándo:** una operación tarda más de lo que justifica el tamaño del cambio.
- **Hacer:** cronometrar cada etapa por dentro y preguntar qué parte produce siempre el mismo resultado.
- **Evidencia (2026-12-21):**
  - Guardar solo la cola: el canvas va al final del `.fig`, se clona el archivo y se reescribe desde ahí. Editar y guardar uno de 8 MB quedó en 9–10 ms y la memoria bajó de 24 a 16 MB. `a_save_that_keeps_the_start_equals_a_whole_one` prueba que los bytes son iguales. Costo: el primer guardado de un archivo ajeno tarda unos 10 ms más.
  - Reusar el esquema ya comprimido: 1,2 ms menos por guardado.
  - Recordar fuentes y párrafos: armar la escena pasó de 46 a 9 ms como máximo.
  - Recordar fuentes y no rearmar páginas sin necesidad: un script de edición pasó de 64 a 22 ms.

## Una edición chica no debe recorrer todo el archivo
- **Cuándo:** una operación nueva necesita saber «a quién más afecta», o los tests de fixtures pasan de segundos a minutos.
- **Hacer:** decidir primero si puede afectar a otros. Vincular mira solo la capa y los modos que la contienen; un cambio de color saltea lo que está dentro de copias; solo un cambio de tamaño recorre todo. Medir con `gold-preview.fig`, que tiene 292 variables: los archivos chicos no lo muestran.
- **Evidencia:** en CPU, vincular un token pasó de 0,55 a 0,06 s y cambiarlo de 0,54 a 0,30 s; los tests del core, de 562 a 83 s, también por correr los scripts en hilos. Cambiar de modo no mejoró (0,64 a 0,69 s) (2026-12-22).

## Paralelizar por cantidad de trabajo, no por unidad del dominio
- **Cuándo:** se agregan hilos y el tiempo casi no baja.
- **Hacer:** repartir capas en partes iguales y que cada hilo también formatee su salida (`spread` en `crates/cli/src/load.rs`). Confirmar que el archivo de prueba supera `PARALLEL_RECORDS`; si no, los hilos ni se usan.
- **Por qué:** una sola página puede tener la mitad de las capas y marca el tiempo total.
- **Evidencia:** un hilo por página no mejoró nada. Por capas, más la descompresión en paralelo, `tree` pasó de 6,1 a 4,5 ms (2026-12-21).

## La CLI no debe cargar frameworks que no usa
- **Cuándo:** se agrega una dependencia del sistema o sube el tiempo de `fastpencil help`.
- **Hacer:** resolver sus funciones en el primer uso con las macros `system!` y `constant!` de `crates/core/src/coretext.rs`. Revisar con `otool -L target/release/fastpencil`: no deben aparecer CoreText ni CoreFoundation.
- **Por qué:** con comandos de 4–5 ms, el arranque es buena parte del total.
- **Evidencia:** `help` tardaba 2,0 ms sin CoreText y 3,3–4,0 ms enlazándolo (medido con carga). La carga diferida del linker funcionó, pero exigía subir la versión mínima de macOS y un `build.rs`; se descartó (2026-12-21).

## Una corrección de seguridad también se vuelve a medir
- **Cuándo:** se cambia cómo se abre, copia o guarda un archivo.
- **Hacer:** repetir `scripts/bench.py` con un nodo a editar. Para editar, leer a memoria en vez de mapear un clon recién hecho.
- **Por qué:** las páginas de un clon nuevo no están en caché y se releen del disco. Copiar atributos después de escribir también fuerza una escritura; `fs::copy` ya los trae.
- **Evidencia:** evitar el SIGBUS con un clon mapeado llevó la edición de 10,7 a unos 30 ms, hasta leer a memoria (2026-12-21).

## 120 fps necesitan `CAMetalDisplayLink` y tres drawables
- **Cuándo:** la app queda cerca de 30 fps aunque el CPU por cuadro sea mínimo.
- **Hacer:** mantener ese par en `crates/app/src/window.rs`. Con CPU por cuadro bajo, mirar el ritmo de presentación antes que el código de dibujo.
- **Evidencia:** 32 fps con `CADisplayLink` y dos drawables, con 0,12 ms de CPU por cuadro; 120 fps después (2026-12-21).

## Conocer el piso antes de prometer un múltiplo
- **Cuándo:** la meta es «x100» o seguir optimizando.
- **Hacer:** calcular primero el mínimo físico e informar cada métrica por separado. Al acercarse al piso, o cuando la mejora ya no se nota al usarlo, parar y preguntar.
- **Por qué:** los buffers de la ventana ocupan unos 60 MB y la pantalla limita a 120 fps: la app no puede ser x100. La CLI sí (x99–x151).
- **Evidencia:** `BENCHMARKS.md`. El trabajo siguió en décimas de milisegundo hasta que hubo que pedir que parara (2026-12-21).

## Leer el archivo en el hilo que dibuja corta la animación
- **Cuándo:** varios agentes editan un diseño grande mientras alguien mueve la vista.
- **Hacer:** leer y preparar la versión nueva en `crates/app/src/reader.rs`; en el hilo principal solo aceptarla (`Doc::accept`). Lo que un agente avisa espera a la versión de la que habla.
- **Evidencia:** 2.900 capas y seis agentes editando: de 95,7 a 117,7 fps y peor cuadro de 73 a 25 ms; aceptar cuesta 1,9 ms (2026-12-22).

## Medir la ventana exige que esté a la vista
- **Cuándo:** una medición de CPU o memoria de la app da casi cero.
- **Hacer:** abrirla con `FASTPENCIL_BACKGROUND=1`, que la deja flotando sin tomar el teclado. macOS no pide cuadros a una ventana tapada, y con la pantalla dormida pide uno por segundo y toda la Mac va más lenta.
- **Evidencia:** la misma ventana pasó de 0 a 25 ms por segundo de CPU con tres agentes trabajando (2026-12-22).

## Las pruebas que recorren diseños enteros necesitan algo de optimización
- **Cuándo:** `cargo test` tarda minutos.
- **Hacer:** `opt-level = 1` en `[profile.dev]`, sin quitar casos.
- **Por qué:** el tiempo es CPU en código sin optimizar, no espera. Las pruebas del core bajaron de 177 a 25 s; recompilar tras un cambio sigue en unos 2 s. La primera compilación tarda más, unos 90 s.
- **Evidencia:** `Cargo.toml` (2026-12-22)
