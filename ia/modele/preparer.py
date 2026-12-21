"""Prépare le dossier du modèle GLiNER pour caviar-ia, à partir de Hugging Face.

    python -m venv venv
    venv\\Scripts\\python -m pip install "torch==2.8.*" --index-url https://download.pytorch.org/whl/cpu
    venv\\Scripts\\python -m pip install gliner "transformers<5" sentencepiece protobuf onnx onnxruntime
    venv\\Scripts\\python preparer.py <dossier de sortie>

Le dossier produit contient model.onnx, tokenizer.json et onnxruntime.dll (environ 600 Mo).
Modèle : urchade/gliner_multi-v2.1, licence Apache 2.0. ONNX Runtime : licence MIT.

Seule la table du vocabulaire (250 000 × 768) est quantifiée en int8 : le fichier passe
de 1,1 Go à 580 Mo, à résultats identiques. Quantifier aussi les multiplications de
l'encodeur, comme le fait GLiNER par défaut, rend le modèle inutilisable (plus rien
n'est trouvé). Le passage par le quantifieur réécrit aussi le graphe, ce qui le rend
environ trois fois plus rapide sur processeur.
"""
import os, shutil, sys, tempfile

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
dll = os.path.join(os.path.dirname(onnxruntime.__file__), "capi", "onnxruntime.dll")
shutil.copy(dll, out)
print(f"{out} : model.onnx, tokenizer.json, onnxruntime.dll {onnxruntime.__version__}")
