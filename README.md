# Batería G435

Muestra junto al reloj de Windows cuánta batería les queda a los **Logitech G435** conectados por su dongle USB, algo que G HUB no hace.

![Historial de batería, con datos de ejemplo](docs/historial.png)

*Historial de la app, con datos de ejemplo.*

- **Porcentaje en el icono**, y horas restantes con su margen de error al pasar el ratón.
- **Avisa cuando queda poco**, pero espera a que no estés jugando, en llamada o escuchando algo.
- **Aprende cuánto dura tu batería** según el tiempo de uso y el volumen.
- **No se conecta a internet** ni necesita G HUB.

## Léelo antes de usarla

- **Cada lectura corta el sonido y el micrófono unos 2 segundos.** El dongle solo da la batería en un modo especial (su "bootloader"), y mientras tanto no pasa audio.
- **El dongle puede quedarse colgado.** Si después de una lectura no vuelve el sonido, desconéctalo y conéctalo de nuevo.
- **El porcentaje es una estimación.** Lo que se mide es el voltaje; por eso siempre aparece un margen, como `84 % ±7`.
- La app no escribe en el firmware y solo envía una lista cerrada de comandos conocidos. Aun así, no es oficial y la usas bajo tu responsabilidad.

## ¿Funciona con los míos?

Necesitas Windows y el dongle con identificador `046D:0ACB`. Para comprobarlo, conéctalo y ejecuta esto en PowerShell:

```powershell
Get-PnpDevice -PresentOnly | Where-Object InstanceId -match 'VID_046D&PID_0A(CB|DF)' | Select-Object InstanceId
```

| Resultado | ¿Funciona? |
|---|---|
| `VID_046D&PID_0ACB` | Sí |
| `VID_046D&PID_0ADF` | No, es una versión más nueva del dongle |
| Nada | Windows no ve ninguno de los dos dongles |

No sirve para los G435 conectados por Bluetooth.

Se ha probado en un solo PC con Windows 11 y un solo dongle, con unas veinte lecturas, manuales y automáticas.

## Instalar

Por ahora no hay un `.exe` para descargar: hay que compilarla una vez.

**1. Instala las herramientas** (si no las tienes) y después abre una ventana nueva de PowerShell:

```powershell
winget install Rustlang.Rustup
winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

**2. Descarga el código**: botón verde **Code → Download ZIP**, y descomprímelo. También puedes usar `git clone`.

**3. Compila**, desde la carpeta donde está `Cargo.toml`:

```powershell
cargo build --release
```

**4. Cópiala a una carpeta fija y ábrela:**

```powershell
New-Item -ItemType Directory -Force "$HOME\G435 Bateria"
Copy-Item "target\release\g435-bateria.exe" "$HOME\G435 Bateria\G435 Bateria.exe"
Start-Process "$HOME\G435 Bateria\G435 Bateria.exe"
```

El icono aparece junto al reloj. Si no lo ves, pulsa la flecha **^** y arrástralo a la barra.

## Primeros pasos

Al principio el icono muestra **?**, porque todavía no hay lecturas. Haz clic en él para abrir el menú:

1. Con los audífonos encendidos y sin nada sonando, elige **Leer ahora**.
2. Pulsa una vez el botón de encendido de los audífonos, mira el color de la luz y márcalo en **La luz sale…**. Esto corrige el porcentaje. La opción está disponible durante los 15 minutos siguientes a una lectura.
3. Si el sonido volvió bien, puedes activar **Leer sola cuando haya silencio**. Viene apagada.
4. Marca **Arrancar con Windows** si quieres que se abra sola.

### El menú

| Opción | Qué hace |
|---|---|
| Leer ahora | Mide la batería. Pregunta antes si detecta audio, una llamada o un juego. |
| La luz sale… | Ajusta la estimación con el color de la luz. |
| Historial | Abre la gráfica y las últimas lecturas en el navegador. |
| Leer sola cuando haya silencio | Activa o desactiva las lecturas automáticas. |
| Avisarme cuando queden… | Elige con cuántas horas restantes te avisa. |
| Arrancar con Windows | La abre al iniciar sesión. |

### El color del icono

| Color | Significado |
|---|---|
| Verde | Hay batería de sobra. |
| Ámbar | Queda un 30 % o menos, o menos horas que las elegidas para el aviso. |
| Rojo | Queda un 15 % o menos, o menos de hora y media. |
| Gris | No hay lecturas o el dongle está desconectado. |

## Cuándo lee sola

Solo si se cumple todo esto:

- lleva un minuto en silencio y ninguna app tiene el audio abierto;
- ninguna app usa el micrófono;
- no hay un juego ni otra cosa a pantalla completa;
- usaste los audífonos en los últimos 20 minutos;
- pasaron al menos 45 minutos desde la última lectura.

Si falla dos veces seguidas, deja de intentarlo hasta que reconectes el dongle.

## Problemas frecuentes

**No vuelve el sonido.** Desconecta el dongle y conéctalo de nuevo.

**"No pude leer la batería".** Comprueba que los audífonos están encendidos y conectados al dongle, no por Bluetooth.

**Nunca lee sola.** El menú dice qué está esperando. Un navegador, Discord o Spotify pueden mantener el audio abierto aunque no suene nada.

**Los puse a cargar y no cambia.** La app no detecta el cable; lo nota en la siguiente lectura. Usa **Leer ahora**.

**El porcentaje no me cuadra.** Marca el color de la luz después de varias lecturas con distinta carga.

**La moví de carpeta y ya no arranca con Windows.** Ábrela desde la carpeta nueva, y desmarca y vuelve a marcar **Arrancar con Windows**.

## Privacidad

Todo se queda en tu PC, en la carpeta `datos` junto al programa: voltajes, fechas, horas de uso, volumen y ajustes. Para no interrumpirte, mira qué apps tienen abierto el audio o el micrófono, pero no graba nada ni guarda sus nombres.

## Desinstalar

Desmarca **Arrancar con Windows**, elige **Salir** y borra la carpeta `G435 Bateria`.

## Para quien quiera tocar el código

| Archivo | Contenido |
|---|---|
| `src/hid.rs` | Comunicación con el dongle |
| `src/modelo.rs` | Porcentaje, margen, consumo aprendido y cuándo leer |
| `src/pc.rs` | Audio, micrófono, pantalla completa y arranque |
| `src/icono.rs` | Dibujo del icono |
| `src/main.rs` | Icono, menú y avisos |

`cargo test` no toca el dongle. Tampoco lo hace este diagnóstico, que muestra lo que detecta la app:

```powershell
& "$HOME\G435 Bateria\G435 Bateria.exe" --estado | Out-String
```

En cambio, `--leer-una-vez` **sí** hace una lectura y corta el audio. Existe un método más rápido (`--leer-una-vez rapido`), pero no se ha probado con esta app.

## Créditos

La comunicación con el dongle y la curva de batería se basan en [G435 Hub](https://github.com/minchiki/g435-hub) y [logitech-g435-battery](https://github.com/deddroid/logitech-g435-battery), ambos con licencia MIT, y en la [investigación de endes](https://dev.to/endes/usb-hid-down-the-rabbit-hole-logitech-g435-dongle-33if). Los avisos de licencia están en [TERCEROS.txt](TERCEROS.txt).

Proyecto no oficial, sin relación con Logitech.

## Autores

- [jeronimoliveros23-maker](https://github.com/jeronimoliveros23-maker)
- [jerorhp-netizen](https://github.com/jerorhp-netizen)

Licencia [MIT](LICENSE).
