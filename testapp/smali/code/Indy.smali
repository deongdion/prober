.class public Lt/smali/Indy;
.super Ljava/lang/Object;

# invoke-custom with call sites, method handle and method type constants (dex 038+).

.method public static bootstrap(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;ILjava/lang/String;)Ljava/lang/invoke/CallSite;
    .registers 6
    const/4 v0, 0x0
    return-object v0
.end method

.method public static calls(II)I
    .registers 4
    invoke-custom {p0, p1}, call_site_0("add", (II)I, 0x7, "extra")@Lt/smali/Indy;->bootstrap(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;ILjava/lang/String;)Ljava/lang/invoke/CallSite;
    move-result v0
    invoke-custom/range {p0 .. p1}, call_site_1("sub", (II)I, -0x1, "")@Lt/smali/Indy;->bootstrap(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;ILjava/lang/String;)Ljava/lang/invoke/CallSite;
    move-result v1
    return v1
.end method

.method public static constants()V
    .registers 2
    const-method-handle v0, invoke-static@Ljava/lang/Integer;->toString(I)Ljava/lang/String;
    const-method-handle v0, invoke-instance@Ljava/lang/Object;->hashCode()I
    const-method-handle v0, static-get@Ljava/lang/Integer;->MAX_VALUE:I
    const-method-handle v0, instance-put@Lt/smali/Indy;->field:I
    const-method-type v1, (IJ[Ljava/lang/String;)V
    return-void
.end method

.method public static polymorphic(Ljava/lang/invoke/MethodHandle;)I
    .registers 4
    const/4 v0, 0x1
    invoke-polymorphic {p0, v0}, Ljava/lang/invoke/MethodHandle;->invokeExact([Ljava/lang/Object;)Ljava/lang/Object;, (I)I
    move-result v1
    invoke-polymorphic/range {p0 .. p0}, Ljava/lang/invoke/MethodHandle;->invoke([Ljava/lang/Object;)Ljava/lang/Object;, ()V
    return v1
.end method

.field public field:I
