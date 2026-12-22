# Técnicas

Formas de trabajar, probar y medir que dieron resultado en este proyecto.

## Usar agentes reales para probar la CLI
- **Cuándo:** cambia `help.txt`, un mensaje de error, el brief de `team` o la sintaxis de `edit`.
- **Hacer:** dar a 3 o 4 subagentes una tarea de diseño real, solo con el brief y `help`, y pedirles cada comando que falló. Si dos tropiezan con lo mismo, corregir la herramienta o el error, no el prompt.
- **Por qué:** quien escribió la CLI no ve lo que falta. Los tests confirman que funciona, no que se entiende.
- **Evidencia:** 4 diseñadores; 3 contaron mal `$1` y `$2` (cuentan capas creadas, no operaciones), y varios no encontraron los valores de `align`, `justify` y `padding` (2026-12-21). Un quinto agente, como líder y solo con la skill, encontró 7 defectos que 107 tests en verde no veían. Poner en el brief lo que los agentes salían a buscar (textos de cada componente, operaciones y claves) bajó de 7–14 a 3–6 llamadas por pantalla, con pantallas distintas y pocas corridas (2026-12-22).

## Ejecutar los ejemplos de las skills, no solo leerlos
- **Cuándo:** cambia la CLI o `plugin/fastpencil`.
- **Hacer:** correr `check.py` (compara los comandos con `help.txt`) y `try.py` (ejecuta los scripts con el binario). Después abrir los PNG: terminar sin error no significa verse bien.
- **Ojo:** `cargo test` no recompila el binario. Correr `cargo build` antes de `try.py`, y `scripts/bundle.sh` para que el `fastpencil` instalado tenga el cambio.
- **Evidencia:** `check.py` pasaba con 0 errores antes de que existiera el binario; `try.py` encontró después un ejemplo que fallaba (2026-12-21).

## Un benchmark vale solo si se comprobó que hizo el trabajo
- **Cuándo:** se mide OpenPencil o la app, sobre todo si el número sale muy bueno.
- **Hacer:** verificar con una captura o un valor que el archivo abrió y el canvas se movió, con el mismo recorrido en ambos. Dejar la ventana visible: tapada no recibe cuadros.
- **Evidencia:** se descartaron corridas que medían la pantalla de bienvenida, un paneo que no se movía (45→45) y recorridos distintos (2026-12-21).

## Comparar versiones alternadas y con la máquina tranquila
- **Cuándo:** la diferencia esperada es de pocos milisegundos.
- **Hacer:** revisar `uptime`, alternar las variantes, hacer varias rondas e informar rangos. Confirmar con `shasum` que los binarios comparados son distintos.
- **Evidencia:** las mediciones con carga 12–16 no sirvieron. Un `sed` que no cambió nada produjo cuatro «variantes» iguales (2026-12-21).

## No abrir una copia de OpenPencil para medir
- **Cuándo:** hace falta comparar con la app original mientras alguien la usa.
- **Hacer:** compilar su editor web y abrirlo aparte. Para la CLI, `scripts/bench.py` ya trabaja sobre copias del archivo.
- **Por qué:** es de instancia única: una copia se cierra y puede pasarle el archivo a la app abierta, aun con otro `HOME`.
- **Evidencia:** la copia terminó en silencio y no quedó corriendo (2026-12-21).

## Comparar el dibujo por píxeles y después mirarlo
- **Cuándo:** cambia `scene.rs`, `coretext.rs` o el shader.
- **Hacer:** exportar los mismos marcos con OpenPencil y FastPencil, medir la diferencia media y abrir los peores casos. Incluir un archivo hecho en Figma, no solo los de OpenPencil.
- **Evidencia:** así aparecieron errores de tamaño óptico de Inter, degradados en texto, contornos de glifos y desenfoque de grupos. Diferencia media final: 0,55–0,93 sobre 255 en seis marcos, en `BENCHMARKS.md` (2026-12-21).

## Editar código por script con verificación
- **Cuándo:** se hacen reemplazos desde la terminal en macOS.
- **Hacer:** usar Python con `assert viejo in texto` antes de reemplazar. En el `sed` de macOS, `-i ''` va antes de la expresión. En zsh, citar los comodines (`--include='*.rs'`). `timeout` no existe: limitar el tiempo desde el programa.
- **Por qué:** un reemplazo que no encuentra nada termina sin error y arruina la prueba siguiente.
- **Evidencia:** pasó con las variantes de hilos y con el primer benchmark de la app (2026-12-21).

## Filmar la ventana encuentra lo que una captura no muestra
- **Hacer:** `fastpencil-app --ui - fin.png "size 1280 560 2; film cuadros 20"` mientras un guion repite ediciones reales de un agente; después armar una hoja de cuadros con `ffmpeg` (`tile`) y mirarla.
- **Por qué:** las capturas del final salían bien. En la hoja se vieron tres defectos de tiempo: la vista tardaba 5 s en cambiar de página, un cursor ajeno y otro flotando en una página vacía.
- **Evidencia:** así se hizo el primer GIF del README (2026-12-22).

## En una skill, `$1` lo reemplaza el programa que la carga
- **Hacer:** escribir `@1` y `@2` en los ejemplos de edición. La CLI acepta las dos formas.
- **Evidencia:** los ejemplos con `$1` llegaban rotos al agente (2026-12-22).

## Antes de publicar, una revisión de alguien que no escribió el cambio
- **Cuándo:** todas las pruebas pasan y el cambio es grande.
- **Hacer:** dar el diff a un revisor nuevo, sin contarle las conclusiones, y pedir pocos hallazgos con su causa y una prueba que los reproduzca. Corregir cada uno con su prueba.
- **Por qué:** con todo en verde encontró un cuelgue, un cierre de la app, un «listo» perdido y diseños guardados dentro del clon del repositorio.
- **Evidencia:** pruebas nuevas en `crates/app/src/viewer/tests.rs` (2026-12-22)
