# Patrones

Cómo estructuramos FastPencil y cuándo aplica cada decisión. Las invariantes están en `AGENTS.md`; acá va el criterio.

## Los límites entre agentes se imponen en el core, no en el prompt
- **Cuándo:** una regla debe cumplirse aunque el agente se equivoque: su área, no pisar a otro, no borrar algo en uso.
- **Hacer:** rechazar la operación en `crates/core/src/edit/ops.rs` (`run_in` con el área) y devolver un error que diga cómo seguir. El brief solo explica la regla.
- **Por qué:** un agente lee el brief una vez y lo interpreta; el core controla cada edición.
- **Evidencia:** `--in <area>`: 16 agentes × 10 ediciones y 160 intentos de salirse de su área, 0 resultados incorrectos (2026-12-21).

## Para diseñar en paralelo: primero lo compartido, después un área por agente
- **Cuándo:** varios subagentes diseñan partes de un mismo producto.
- **Hacer:** el líder recorre el objetivo de cada pantalla y crea antes todo lo que pide, con sus estados: tokens (también el de error), logo, botones, inputs con error, switches. Revisa que respeten la paleta. Después reparte con `fastpencil team` y cada agente edita con `--in <area>`.
- **Por qué:** lo que no existe al repartir, cada agente lo inventa por su cuenta; lo compartido con un error se corrige una vez por agente.
- **Evidencia:** 4 diseñadores reales: 72 s contra 241 s sumados (x3,3, una sola corrida). Dos dibujaron logos distintos y dos marcaron el mismo borde fuera de paleta en los componentes compartidos (2026-12-21). Con un kit sin color de error ni switch, uno resolvió el error sin rojo y otro dibujó el switch a mano (2026-12-22).

## La app es un visor; toda capacidad nueva va a la CLI
- **Cuándo:** se pide una función o aparece la tentación de sumar un panel, un menú o un control de edición.
- **Hacer:** agregarla como operación de `fastpencil`. En la app solo entra lo que ayuda a mirar: canvas, pestañas, copiar un componente como PNG.
- **Por qué:** diseña el agente y la persona mira. El primer editor completo se descartó por este motivo.
- **Evidencia:** al reescribirla como visor, `crates/app` bajó de 4.355 a 2.900 líneas (2026-12-21).

## Los crates de upstream se tocan solo con una razón medida
- **Cuándo:** un cambio parece más fácil dentro de `crates/fig` o `crates/scene-graph`.
- **Hacer:** resolverlo en `crates/core`. Si no se puede, dejar un cambio mínimo, aislado y con su medición.
- **Por qué:** upstream se mueve muy rápido (1.727 commits en 90 días) y cada diferencia complica traer sus mejoras.
- **Evidencia:** la excepción es `parse_canvas` en `crates/fig/src/container.rs`, que descomprime dos bloques a la vez (2026-12-21).
