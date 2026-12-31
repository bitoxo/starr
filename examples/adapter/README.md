# A sample adapter, and a check for yours

An adapter is a program of your own that gets the albums members want from Starr and delivers their files. **Experimental, from Starr 0.17.0.** How to use what is here, step by step: [Build your own adapter](https://bitoxo.github.io/starr/build-an-adapter/).

| File | What it is |
| --- | --- |
| [adapter.py](adapter.py) | A complete adapter that delivers from a folder of your own files. Replace its function `bring` to make it yours. |
| [check.py](check.py) | Plays Starr for an adapter in any language and says what it does right and wrong: `python3 check.py -- python3 adapter.py` |
| [exchanges.json](exchanges.json) | Calls and answers of the interface, compared with the real server by Starr's own tests. |
| [test.py](test.py) | The tests of these files. |

Both programs need Python 3.9 or newer and nothing else. You may copy and change the sample for your own adapter; it has the license of Starr, [GPL-3.0-or-later](../../LICENSE).

Where the files come from, and whether you may use them, is up to whoever writes an adapter and whoever runs it.
