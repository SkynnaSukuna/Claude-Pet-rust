# Сторонние компоненты и источники

Этот документ сопровождает исходники и готовый Windows-релиз Claude-Pet-rust.
Уведомления ниже относятся к указанным компонентам; они не заменяют лицензии
и не назначают общую лицензию всему проекту.

## Исходный Claude-Pet

- Проект: [Nomadvorga/Claude-Pet](https://github.com/Nomadvorga/Claude-Pet).
- Автор / владелец исходного репозитория: **Nomadvorga**.
- Использованная база: ветка `rust`, коммит
  [`b1f94fa5dcd876f793bc42ac175c461877a8b103`](https://github.com/Nomadvorga/Claude-Pet/tree/b1f94fa5dcd876f793bc42ac175c461877a8b103).
- Происхождение: Rust-приложение, базовые спрайты и поведение питомца,
  музыкальная система, меню и Windows-интеграция развивают этот проект.

На момент проверки в указанном Rust-дереве отдельный файл `LICENSE` не найден.
В этом форке не заявляется, что весь исходный Claude-Pet или весь форк выпущен
под MIT, LGPL либо иной новой общей лицензией. Авторство исходного проекта сохранено.

## Ладонь PatPat

- Проект: [LopyMine/PatPat](https://github.com/LopyMine/PatPat).
- Авторы: **LopyMine, nikita51**.
- Лицензия исходного ресурса: **LGPL-3.0-only** согласно лицензии PatPat.
- Оригинальная текстура:
  [`src/main/resources/assets/patpat/textures/default/patpat.png`](https://github.com/LopyMine/PatPat/blob/7ef9d5484e311cd8f24d1ec02acb364172cec5e5/src/main/resources/assets/patpat/textures/default/patpat.png).
- Коммит, в котором добавлена совпадающая текстура:
  [`7ef9d5484e311cd8f24d1ec02acb364172cec5e5`](https://github.com/LopyMine/PatPat/commit/7ef9d5484e311cd8f24d1ec02acb364172cec5e5).

В этом репозитории сохранены:

| Файл | Назначение |
| :-- | :-- |
| [`assets/patpat-hand-source.png`](assets/patpat-hand-source.png) | Неизменённая исходная PNG-текстура: 560 × 112, пять кадров |
| [`src/patpat-hand.rgba`](src/patpat-hand.rgba) | Изменённая форма ресурса для встраивания в EXE: пять кадров 32 × 32 RGBA |
| [`scripts/rebuild-patpat.py`](scripts/rebuild-patpat.py) | Исходный код преобразования и проверки результата |
| [`licenses/LGPL-3.0.txt`](licenses/LGPL-3.0.txt) | Полный текст GNU Lesser General Public License v3 |
| [`licenses/GPL-3.0.txt`](licenses/GPL-3.0.txt) | Полный текст GNU General Public License v3, дополняемый LGPL |

**Изменения ресурса в форке:** каждый кадр 112 × 112 уменьшен до 32 × 32
фильтром Lanczos, преобразован в RGBA и записан последовательно в один бинарный файл.
Именно это изменённое представление используется анимацией и включено в EXE.
Код поведения PatPat в приложении не взят из Minecraft-мода. Иллюстрация PatPat
в документации показывает встроенный ресурс.

SHA-256 исходной PNG:

```text
37d5164171b237631712d4d876f0998fca250d7308b7a265d15d24054181c896
```

SHA-256 встроенного RGBA:

```text
a202aed1183f08171ddabf48aea153e0e17b342a79092603044446d5b4f06bb5
```

Исходная форма ресурса, преобразователь и лицензии входят в архив исходников,
подготовленный скриптом релиза. Уведомления и тексты лицензий также входят в ZIP
с приложением. Старый комплект прочих ресурсов Minecraft не используется и удалён.

## Microsoft windows-rs

- Проект: [microsoft/windows-rs](https://github.com/microsoft/windows-rs).
- Правообладатель: **Microsoft Corporation**.
- Используемые пакеты `windows` и связанные пакеты `windows-*` зафиксированы в
  [`Cargo.lock`](Cargo.lock).
- Лицензирование проекта windows-rs: **MIT OR Apache-2.0**.
  Для распространяемого здесь компонента используется вариант MIT.
- Уведомление и полный текст MIT: [`licenses/windows-rs-MIT.txt`](licenses/windows-rs-MIT.txt).

## Проверка обновлений: Serde и JSON

Разбор ответа GitHub использует `serde`, `serde_core`, `serde_derive` и `serde_json`
([serde-rs](https://github.com/serde-rs)), а также `itoa`, `memchr`, `zmij` и `syn`.
Точные версии зафиксированы в [`Cargo.lock`](Cargo.lock). Для этих зависимостей выбран
вариант **MIT**; полные тексты из соответствующих опубликованных пакетов сохранены
в [`licenses`](licenses/):

- [`serde-1.0.229-MIT.txt`](licenses/serde-1.0.229-MIT.txt),
  [`serde_core-1.0.229-MIT.txt`](licenses/serde_core-1.0.229-MIT.txt),
  [`serde_derive-1.0.229-MIT.txt`](licenses/serde_derive-1.0.229-MIT.txt);
- [`serde_json-1.0.154-MIT.txt`](licenses/serde_json-1.0.154-MIT.txt);
- [`itoa-1.0.19-MIT.txt`](licenses/itoa-1.0.19-MIT.txt);
- [`memchr-2.8.3-MIT.txt`](licenses/memchr-2.8.3-MIT.txt) — Andrew Gallant;
- [`zmij-1.0.23-MIT.txt`](licenses/zmij-1.0.23-MIT.txt);
- [`syn-3.0.10-MIT.txt`](licenses/syn-3.0.10-MIT.txt) — компонент сборки derive.

## Стандартная библиотека Rust

Собранный EXE содержит стандартную библиотеку Rust.
Проект Rust распространяется по **MIT OR Apache-2.0**; для её распространения здесь
используется вариант MIT. Текст и уведомления приведены в
[`licenses/Rust-MIT.txt`](licenses/Rust-MIT.txt).
Источник: [rust-lang/rust](https://github.com/rust-lang/rust).

## Изображения документации

Снимки рабочего стола и меню сделаны с работающего приложения.
Сезонная галерея, баннер и демонстрации поведения получены из рендера этого же проекта.
Для снимков использован нейтральный фон; личные окна и данные пользователя не включены.
Атрибуция встроенных изображений, включая ладонь PatPat, сохраняется согласно разделам выше.
