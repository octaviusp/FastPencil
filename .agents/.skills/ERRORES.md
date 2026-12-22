# Errores

Fallas reales de este proyecto: cómo se ven, por qué pasan y cómo evitarlas.

## Una edición puede decir «ok» y dejar mal el diseño
- **Síntoma:** código de salida 0 y tests verdes, pero cambian capas que nadie tocó, una instancia muestra lo viejo o el dibujo no cambia.
- **Causa:** el efecto cruza relaciones que la operación no miró: instancias, swaps, overrides, grupos, variables, glifos guardados o cambios pendientes del mismo script.
- **Hacer:** por cada operación nueva o modificada en `crates/core/src/edit/`, probar una propiedad general sobre todas las capas de todos los fixtures, no un ejemplo. Modelo: `a_change_of_looks_moves_nothing_in_any_file` en `edit/tests/looks.rs`. Después, pedir una revisión independiente que busque «salió 0 y quedó mal».
- **Evidencia:** con todos los tests en verde, tres revisiones encontraron más de 30 problemas; en la última, los dos más graves solo aparecían en un archivo hecho en Figma (`gold-preview.fig`). Cambiar solo la opacidad alteraba tamaños en 31 de 38 capas de `slots.fig` (2026-12-21).

## Un id que se repite edita otra cosa sin avisar
- **Síntoma:** se copia un id que mostró `tree` dentro de una instancia, `edit` responde bien y cambia el componente, no esa copia.
- **Causa:** lo que hay dentro de una copia no tiene registro propio: comparte el id con el componente.
- **Hacer:** todo comando que muestre una capa imprime `Page::address` (`1:32/1:22`), y todo el que la recibe la resuelve con `select::find`. Nunca `Node::id` para algo que el agente pueda volver a usar.
- **Evidencia:** lo encontró un agente que solo tenía la skill; test `a_layer_in_a_copy_has_an_address_of_its_own` (2026-12-22).

## El valor de un token se guarda resuelto fuera de las copias
- **Síntoma:** cambia el token o el modo y las copias se actualizan, pero el componente y las capas propias siguen con el valor viejo. En archivos hechos en Figma puede pasar aunque en los de FastPencil funcione.
- **Causa:** el registro propio guarda el valor ya resuelto; solo las instancias resuelven colores al leer. Además, Figma nombra variables y colecciones por `assetRef.key`, no por guid.
- **Hacer:** antes del cambio anotar qué muestra cada capa vinculada (`remember`) y al final guardar solo lo que cambió (`follow`), en `crates/core/src/edit/ops/follow.rs`. No repintar todo lo vinculado: altera capas cuyo valor guardado ya difería. El alfa va en `opacity`, donde lo leen otros programas.
- **Evidencia:** tests `tokens_and_modes_leave_no_saved_value_behind_in_any_file` y `a_binding_or_the_mode_it_is_in_moves_nothing_in_any_file`, sobre todos los fixtures (2026-12-22).

## Un test que acepta cualquier error no prueba nada
- **Síntoma:** test en verde y la función falla en un archivo real.
- **Causa:** al recorrer fixtures se saltean los casos que fallan con `if run(...).is_ok()`, y el error buscado cae ahí.
- **Hacer:** aceptar solo el error esperado y nombrarlo (`error.to_string().contains("library")`), y exigir una cantidad mínima de casos aplicados.
- **Evidencia:** así quedó oculto que `mode=` fallaba en `gold-preview.fig` porque sus paradas de degradado son un `struct` y no un mensaje, que no admite campos sueltos (2026-12-22).

## Un campo ausente en `.fig` no significa lo que parece
- **Síntoma:** marcos de ancho fijo que se encogen, solo en algunos archivos.
- **Causa:** se supuso el valor por defecto. `stackCounterSizing` ausente es «fijo», pero `stackPrimarySizing` ausente es «ajustar al contenido».
- **Hacer:** copiar el valor por defecto que usa upstream en `crates/fig/src/properties/geometry.rs`, sin deducirlo por simetría.
- **Evidencia:** `sizing` en `crates/core/src/page.rs`; fue el hallazgo más grave de la primera revisión (2026-12-21).

## Las variables de una capa se guardan en tres lugares
- **Síntoma:** el valor nuevo se guarda, pero FastPencil u OpenPencil siguen mostrando el de la variable.
- **Causa:** el vínculo vive en `variableConsumptionMap`, en `parameterConsumptionMap` y en el dato de plugin `open-pencil/boundVariables`.
- **Hacer:** vincular y desvincular siempre en los tres. Los nombres de propiedad salen de `crates/scene-graph/src/bindings/fields.rs` (`gap` es `itemSpacing`). Verificar abriendo el resultado con OpenPencil.
- **Evidencia:** `crates/core/src/edit/ops/bind.rs` (2026-12-21).

## Renombrar de forma atómica no evita perder ediciones
- **Síntoma:** varios procesos editan el mismo archivo, todos informan éxito y faltan cambios.
- **Causa:** cada uno leyó la versión vieja. El renombrado evita archivos a medias, no lecturas desactualizadas.
- **Hacer:** tomar el candado antes de leer y soltarlo después de guardar. Contra programas que no lo respetan, volver a mirar el archivo justo antes de renombrar; queda una ventana mínima que no se puede cerrar.
- **Evidencia:** 20 ediciones en paralelo: sobrevivían 3; con el candado, 40 de 40 (2026-12-21).

## Mapear en memoria un archivo ajeno puede matar el proceso
- **Síntoma:** cierre con SIGBUS (código 138) mientras otro programa escribe el `.fig`.
- **Causa:** si otro programa trunca el archivo en su lugar, las páginas mapeadas dejan de existir.
- **Hacer:** `open` solo para leer y terminar, `open_to_edit` para editar (copia en memoria) y `open_kept` para mantenerlo abierto (clon privado).
- **Evidencia:** `crates/core/src/file.rs`; reproducido con `fs::write` sobre un archivo abierto (2026-12-21).

## Lo que muestra la ventana depende de la página, y la página cambia después
- **Síntoma:** un cursor aparece sobre la pantalla de otro agente, o la vista se queda en el kit mientras el equipo ya trabaja en otra página.
- **Causa:** el aviso llegó cuando se mostraba otra página; su posición quedó en coordenadas de esa. Y quien reparte áreas parecía ocupado donde ya había terminado.
- **Hacer:** guardar en qué página vale una posición (`Agent::placed`) y ubicarla al llegar. Probar siempre con un líder que trabaja en una página y reparte áreas en otra.
- **Evidencia:** `a_lead_that_gives_out_areas_takes_the_view_there` en `crates/app/src/viewer/tests.rs` (2026-12-22).

## Lo que llega mientras otro hilo lee no puede quedar esperando al próximo evento
- **Cuándo:** se guarda un aviso «para después» porque el archivo se está leyendo.
- **Hacer:** al terminar la lectura, volver a mirar lo guardado aunque el archivo no haya cambiado. Los índices de capas guardados (selección, cajas de ⇧, zonas de clic) se buscan otra vez en la versión nueva o se descartan.
- **Por qué:** un `done` justo después de un `edit` no trae otro cambio que lo despierte: la pantalla quedaba «trabajando». Un índice viejo cierra la app o elige otra capa.
- **Evidencia:** `what_is_told_while_a_version_is_read_is_heard` y `a_box_that_adds_to_the_pick_outlives_an_edit` en `crates/app/src/viewer/tests.rs` (2026-12-22)

## Correr algo «hasta que no choque» puede no terminar nunca con decimales
- **Cuándo:** un `while` mueve una caja justo al borde de otra y vuelve a preguntar si se tocan.
- **Hacer:** mover más de lo que cuenta como choque y poner un tope de vueltas.
- **Por qué:** `(a - 4 - ancho) + ancho + 4` puede dar más que `a` en `f32`: 2,8 % de las posiciones dejaban la ventana colgada.
- **Evidencia:** `status` en `crates/app/src/paint.rs`, prueba `two_agents_on_one_board_are_drawn_wherever_it_is` (2026-12-22)

## Las letras de una fuente variable son formas superpuestas
- **Cuándo:** se dibujan los contornos de una fuente variable y aparece un escalón o un borde más oscuro.
- **Hacer:** unir los contornos al cargar cada letra (`CGPathCreateCopyByNormalizing`).
- **Por qué:** la «D» de Inter tiene dos contornos; el borde que comparten se cuenta dos veces.
- **Evidencia:** `crates/core/src/coretext.rs` (2026-12-22)
