import ort from 'onnxruntime-node';
for (const f of process.argv.slice(2)) {
  const s = await ort.InferenceSession.create(f);
  console.log(f, s.inputNames, s.outputNames, JSON.stringify(s.inputMetadata ?? ''), JSON.stringify(s.outputMetadata ?? ''));
}
