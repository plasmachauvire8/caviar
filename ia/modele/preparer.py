"""Prépare le dossier du modèle GLiNER pour caviar-ia, à partir de Hugging Face.

    python -m venv venv
    venv\\Scripts\\python -m pip install "torch==2.8.*" --index-url https://download.pytorch.org/whl/cpu
    venv\\Scripts\\python -m pip install gliner "transformers<5" sentencepiece protobuf onnx onnxruntime
    venv\\Scripts\\python preparer.py <dossier de sortie>

Le dossier produit contient model.onnx, tokenizer.json et onnxruntime.dll (environ 600 Mo),
avec les licences dans licences/. Modèle : urchade/gliner_multi-v2.1, licence Apache 2.0,
dérivé de microsoft/mdeberta-v3-base, licence MIT. ONNX Runtime : licence MIT.

Seule la table du vocabulaire (250 000 × 768) est quantifiée en int8 : le fichier passe
de 1,1 Go à 580 Mo, à résultats identiques. Quantifier aussi les multiplications de
l'encodeur, comme le fait GLiNER par défaut, rend le modèle inutilisable (plus rien
n'est trouvé). Le passage par le quantifieur réécrit aussi le graphe, ce qui le rend
environ trois fois plus rapide sur processeur.
"""
import os, shutil, sys, tempfile

import importlib.metadata

import onnx
import onnxruntime
from gliner import GLiNER
from onnxruntime.quantization import QuantType, quantize_dynamic

out = os.path.abspath(sys.argv[1])
os.makedirs(out, exist_ok=True)
with tempfile.TemporaryDirectory() as tmp:
    model = GLiNER.from_pretrained("urchade/gliner_multi-v2.1")
    model.export_to_onnx(tmp, quantize=False)
    path = os.path.join(tmp, "model.onnx")
    graph = onnx.load(path, load_external_data=False).graph
    weights = {i.name: i for i in graph.initializer}
    vocab = [n.name for n in graph.node if n.op_type == "Gather" and n.input[0] in weights and len(weights[n.input[0]].dims) == 2]
    assert len(vocab) == 1, vocab
    quantize_dynamic(path, os.path.join(out, "model.onnx"), nodes_to_quantize=vocab, op_types_to_quantize=["Gather"],
                     weight_type=QuantType.QInt8)
    shutil.copy(os.path.join(tmp, "tokenizer.json"), out)
# Licences : celle du modèle (Apache 2.0, même texte que la bibliothèque gliner), celle de
# mdeberta (MIT, absente du dépôt Hugging Face, d'où le texte ci-dessous) et celles d'ONNX Runtime.
lic = os.path.join(out, "licences")
os.makedirs(lic, exist_ok=True)
apache = [f for f in importlib.metadata.distribution("gliner").files if f.name == "LICENSE"][0]
shutil.copy(apache.locate(), os.path.join(lic, "gliner_multi-v2.1.Apache-2.0.txt"))
with open(os.path.join(lic, "mdeberta-v3-base.MIT.txt"), "w", encoding="utf-8", newline="\n") as f:
    f.write("""microsoft/mdeberta-v3-base, https://huggingface.co/microsoft/mdeberta-v3-base

MIT License

Copyright (c) Microsoft Corporation.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
""")
ort = os.path.dirname(onnxruntime.__file__)
shutil.copy(os.path.join(ort, "LICENSE"), os.path.join(lic, "onnxruntime.MIT.txt"))
shutil.copy(os.path.join(ort, "ThirdPartyNotices.txt"), os.path.join(lic, "onnxruntime.ThirdPartyNotices.txt"))
with open(os.path.join(out, "LISEZMOI.txt"), "w", encoding="utf-8", newline="\n") as f:
    f.write(f"""Modèle GLiNER pour caviar-ia (https://github.com/plasmachauvire8/caviar)

Placer ce dossier, nommé gliner, à côté de caviar-ia.exe ou dans %LOCALAPPDATA%\\Caviar\\gliner.
Ou l'indiquer : caviar-ia --gliner <dossier> texte.txt

Contenu : urchade/gliner_multi-v2.1 converti en ONNX (table du vocabulaire quantifiée en int8),
son tokenizer.json et onnxruntime.dll {onnxruntime.__version__}. Fabriqué par ia/modele/preparer.py.
Licences dans licences/ : Apache 2.0 (modèle), MIT (mdeberta-v3-base, ONNX Runtime).
onnxruntime.dll demande le redistribuable Visual C++ 2015-2022 (x64).

GLiNER model for caviar-ia. Put this folder, named gliner, next to caviar-ia.exe or in
%LOCALAPPDATA%\\Caviar\\gliner. Licenses in licences/. onnxruntime.dll needs the
Visual C++ 2015-2022 (x64) redistributable.
""")
dll = os.path.join(os.path.dirname(onnxruntime.__file__), "capi", "onnxruntime.dll")
shutil.copy(dll, out)
print(f"{out} : model.onnx, tokenizer.json, onnxruntime.dll {onnxruntime.__version__}")
