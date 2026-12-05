# Изображения README

## Что показано

- [`desktop.png`](images/desktop.png) и [`menu.png`](images/menu.png) — снимки
  работающего Windows-приложения на нейтральном фоне, обрезанные до нужной области.
- [`seasons.png`](images/seasons.png) — четыре сцены, отрисованные логикой сезонов
  и спрайтами проекта через пример `seasonal_preview`.
- [`patpat.gif`](images/patpat.gif) — 40 кадров настоящего состояния `Brain`:
  удержание PatPat, затем отпускание.
- [`harness.png`](images/harness.png) — отрисованное состояние питомца с ноутбуком.
- [`update.png`](images/update.png) — полная реплика `update`, отрисованная примером `pet_preview`.
- [`banner.png`](images/banner.png) — оформление README со спрайтом из приложения.

Галерея и демонстрации поведения используют однотонный фон для читаемости.
Снимки экрана не содержат окон с личными данными. Источник ладони PatPat и его
условия использования указаны в [THIRD_PARTY_NOTICES](../THIRD_PARTY_NOTICES.md).

## Повторная генерация превью

Из корня репозитория в Windows:

```powershell
cargo run --locked --example seasonal_preview -- target/readme-preview/seasons
cargo run --locked --example pet_preview -- target/readme-preview/pet
python -m pip install Pillow==12.3.0
python scripts/render-readme.py
```

Для отдельной проверки осыпания снега с окон и опоры питомца и зимних украшений
на сугробах запустите:

```powershell
cargo run --locked --example snow_preview -- target/snow-preview
```

Пример сохраняет по 40 последовательных PPM-кадров в подкаталогах `shed` и `support`.
Он использует физику и рендер приложения, без открытия окон и изменения настроек.

Пиксельный портрет автора оригинала по присланной аватарке находится в `author-portrait.png`;
`author-portrait-preview.png` показывает те же пиксели с увеличением без сглаживания.
В приложении используется та же индексированная палитра, встроенная в Rust-модуль.

Редкие события можно просмотреть без ожидания у рабочего стола:

```powershell
cargo run --locked --example easter_preview -- target/easter-preview
```

Пример детерминированно дожидается событий в модели, затем сохраняет последовательные
PPM-кадры в `snow-roll`, `author`, `ufo` и `leaf-crown`. Используются настоящие состояния
питомца и рендер приложения; настройки и вероятность пасхалок в EXE не меняются.

Для экспорта сцены с автором в README:

```powershell
python scripts/render-easter.py
```

Скрипт создаёт [`author-easter-egg.png`](images/author-easter-egg.png) и
[`author-easter-egg.gif`](images/author-easter-egg.gif). Он обрезает пустое пространство
вокруг сцены и увеличивает пиксели вдвое без сглаживания. GIF показывает 8,5 секунды
настоящей анимации, включая поклон, взмах лапой и уход портрета. Фон выбран для
читаемости; в приложении он прозрачный. Параметр `--input` позволяет указать другую
папку со свежими PPM-кадрами.

Python и Pillow нужны только для подготовки иллюстраций и ресурса ладони.
Для сборки или запуска приложения они не требуются. Скрипт оформления использует
шрифты Segoe UI из Windows. Снимки `desktop.png` и `menu.png` он не меняет;
при обновлении интерфейса их нужно сделать заново с работающего приложения.

Проверка встроенного ресурса ладони без его изменения:

```powershell
python scripts/rebuild-patpat.py --check
```

Для намеренного восстановления `src/patpat-hand.rgba` из исходного PNG запустите
ту же команду без `--check`. Алгоритм, размеры и контрольные суммы задокументированы
в уведомлениях о сторонних компонентах.
