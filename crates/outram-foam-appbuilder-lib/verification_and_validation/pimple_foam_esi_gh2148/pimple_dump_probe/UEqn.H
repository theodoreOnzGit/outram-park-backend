// Solve the Momentum equation

MRF.correctBoundaryVelocity(U);

tmp<fvVectorMatrix> tUEqn
(
    fvm::ddt(U) + fvm::div(phi, U)
  + MRF.DDt(U)
  + turbulence->divDevReff(U)
 ==
    fvOptions(U)
);
fvVectorMatrix& UEqn = tUEqn.ref();

UEqn.relax();

dump("stressDiv", fvc::div((turbulence->nuEff())*dev2(T(fvc::grad(U))))().primitiveField());
dump("gradU_xx", fvc::grad(U)().component(0)().primitiveField());
if (dumpStep == 1)
{
    dump("mesh_C", mesh.C().primitiveField());
    dump("mesh_V", mesh.V().field());
    dump("mesh_Sf", mesh.Sf().primitiveField());
    dump("mesh_magSf", mesh.magSf().primitiveField());
    dump("mesh_Cf", mesh.Cf().primitiveField());
    dump("mesh_w", mesh.weights().primitiveField());
    dump("mesh_dc", mesh.deltaCoeffs().primitiveField());
    forAll(mesh.boundary(), pi)
    {
        dump("mesh_dcb_" + Foam::name(pi), mesh.deltaCoeffs().boundaryField()[pi]);
    }
}
dump("A_diag", UEqn.diag());
dump("A_upper", UEqn.upper());
dump("A_lower", UEqn.lower());
dump("A_source", UEqn.source());
forAll(U.boundaryField(), pi)
{
    dump("A_intCoeffs_" + Foam::name(pi), UEqn.internalCoeffs()[pi]);
    dump("A_bouCoeffs_" + Foam::name(pi), UEqn.boundaryCoeffs()[pi]);
}
dump("gradp", fvc::grad(p)().primitiveField());

fvOptions.constrain(UEqn);

if (pimple.momentumPredictor())
{
    solve(UEqn == -fvc::grad(p));

    fvOptions.correct(U);
    dump("Upred", U.primitiveField());
}
